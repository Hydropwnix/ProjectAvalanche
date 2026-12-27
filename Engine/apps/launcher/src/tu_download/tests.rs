use std::net::TcpListener;
use std::sync::Arc;
use std::thread::JoinHandle;

use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use ureq::tls::{Certificate, RootCerts, TlsConfig};

use super::*;

fn payload() -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..1024u32).map(|i| (i * 7 % 251) as u8).collect();
    bytes[CONTENT_ID_AT..CONTENT_ID_AT + 20].copy_from_slice(&[0xC1; 20]);
    bytes
}

fn pin_of(bytes: &[u8]) -> Pin {
    let sha256: [u8; 32] = Sha256::digest(bytes).into();
    Pin { name: "tu00000002_00000000", size: bytes.len() as u64, sha256, content_id: [0xC1; 20] }
}

fn times() -> Times {
    Times { idle: Duration::from_secs(1), pace_window: Duration::from_secs(1), pace_bytes: 512 }
}

struct Site {
    url: Url,
    net: Web,
    server: JoinHandle<()>,
}

fn serve(answer: impl FnOnce(&mut dyn std::io::Write, u16) + Send + 'static) -> Site {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_der = ca.self_signed(&ca_key).unwrap().der().to_vec();
    let issuer = Issuer::new(ca, ca_key);
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["127.0.0.1".to_owned()]).unwrap().signed_by(&key, &issuer).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let _ = rustls::crypto::ring::default_provider().install_default();
    let config =
        rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(vec![leaf.der().clone()], key).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let mut tls = rustls::Stream::new(&mut tls, &mut stream);
        let mut request = Vec::new();
        let mut byte = [0u8; 1];
        while !request.ends_with(b"\r\n\r\n") {
            match tls.read(&mut byte) {
                Ok(1) => request.push(byte[0]),
                _ => return,
            }
        }
        answer(&mut tls, port);
        let _ = tls.flush();
        tls.conn.send_close_notify();
        let _ = tls.flush();
    });
    let roots = vec![Certificate::from_der(&ca_der).to_owned()];
    let net =
        Web::with(Addresses::Https, TlsConfig::builder().root_certs(RootCerts::Specific(Arc::new(roots))).build());
    let url = Url::parse(&format!("https://127.0.0.1:{port}/Resources/Lib/TitleUpdate.php?tuid=22466")).unwrap();
    Site { url, net, server }
}

fn head(out: &mut dyn std::io::Write, status: &str, length: Option<usize>) {
    let length = length.map_or(String::new(), |n| format!("Content-Length: {n}\r\n"));
    write!(out, "HTTP/1.1 {status}\r\nContent-Type: application/force-download\r\n{length}Connection: close\r\n\r\n")
        .unwrap();
}

fn fetched(
    pin: &Pin,
    answer: impl FnOnce(&mut dyn std::io::Write, u16) + Send + 'static,
) -> (Result<(), Failure>, Option<Vec<u8>>, u64) {
    let site = serve(answer);
    let dir = std::env::temp_dir().join(format!("ssx-tu-download-{}-{}", std::process::id(), site.url.port().unwrap()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join(pin.name);
    let watch = Watch::default();
    let result = fetch(&site.net, &site.url, pin, &to, &watch, times());
    site.server.join().unwrap();
    let file = std::fs::read(&to).ok();
    std::fs::remove_dir_all(&dir).unwrap();
    (result, file, watch.received())
}

#[test]
fn the_file_comes_whole_and_checked() {
    let bytes = payload();
    let pin = pin_of(&bytes);
    let body = bytes.clone();
    let (result, file, received) = fetched(&pin, move |out, _| {
        head(out, "200 OK", Some(body.len()));
        out.write_all(&body).unwrap();
    });
    assert_eq!(result, Ok(()));
    assert_eq!((file.as_deref(), received), (Some(&bytes[..]), 1024));
    let body = bytes.clone();
    let (result, file, _) = fetched(&pin, move |out, _| {
        head(out, "200 OK", None);
        out.write_all(&body).unwrap();
    });
    assert_eq!((result, file.as_deref()), (Ok(()), Some(&bytes[..])));
}

#[test]
fn a_longer_answer_is_refused_at_its_head_or_its_first_byte_more() {
    let bytes = payload();
    let pin = pin_of(&bytes);
    let (result, file, _) = fetched(&pin, |out, _| head(out, "200 OK", Some(1025)));
    assert_eq!((result, file), (Err(Failure::TooLong(1025)), None), "said: nothing written");
    let mut more = bytes.clone();
    more.push(0);
    let (result, _, received) = fetched(&pin, move |out, _| {
        head(out, "200 OK", None);
        out.write_all(&more).unwrap();
    });
    assert_eq!(result, Err(Failure::TooLong(1025)));
    assert!(received <= 1024, "never past the size: {received}");
}

#[test]
fn a_shorter_answer_is_refused() {
    let bytes = payload();
    let pin = pin_of(&bytes);
    let (result, _, _) = fetched(&pin, |out, _| head(out, "200 OK", Some(1023)));
    assert_eq!(result, Err(Failure::TooShort(1023)));
    let less = bytes[..1000].to_vec();
    let (result, _, _) = fetched(&pin, move |out, _| {
        head(out, "200 OK", None);
        out.write_all(&less).unwrap();
    });
    assert_eq!(result, Err(Failure::TooShort(1000)));
    let less = bytes[..1000].to_vec();
    let (result, _, _) = fetched(&pin, move |out, _| {
        head(out, "200 OK", Some(1024));
        out.write_all(&less).unwrap();
    });
    assert!(matches!(result, Err(Failure::Broken(_) | Failure::TooShort(1000))), "{result:?}");
}

#[test]
fn other_bytes_are_refused_by_the_hash_and_the_content_id() {
    let bytes = payload();
    let mut other = bytes.clone();
    other[10] ^= 1;
    let (result, _, _) = fetched(&pin_of(&bytes), move |out, _| {
        head(out, "200 OK", Some(other.len()));
        out.write_all(&other).unwrap();
    });
    assert_eq!(result, Err(Failure::Hash));
    let pin = Pin { content_id: [0xC2; 20], ..pin_of(&bytes) };
    let body = bytes.clone();
    let (result, _, _) = fetched(&pin, move |out, _| {
        head(out, "200 OK", Some(body.len()));
        out.write_all(&body).unwrap();
    });
    assert_eq!(result, Err(Failure::ContentId));
}

#[test]
fn a_redirect_to_http_and_an_error_status_are_refused() {
    let pin = pin_of(&payload());
    let (result, _, _) = fetched(&pin, |out, port| {
        write!(out, "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/file\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    assert!(matches!(&result, Err(Failure::Unreachable(why)) if why.contains("does not ask")), "{result:?}");
    for (status, code) in [("503 Service Unavailable", 503), ("404 Not Found", 404)] {
        let (result, file, _) = fetched(&pin, move |out, _| head(out, status, Some(0)));
        assert_eq!((result, file), (Err(Failure::Status(code)), None));
    }
}

#[test]
fn a_body_that_stops_or_trickles_ends_the_download() {
    let bytes = payload();
    let pin = pin_of(&bytes);
    let first = bytes[..100].to_vec();
    let (result, _, received) = fetched(&pin, move |out, _| {
        head(out, "200 OK", Some(1024));
        out.write_all(&first).unwrap();
        out.flush().unwrap();
        std::thread::sleep(Duration::from_secs(3));
    });
    assert!(matches!(result, Err(Failure::Stalled(_))), "{result:?}");
    assert_eq!(received, 100);
    let slow = bytes.clone();
    let (result, _, _) = fetched(&pin, move |out, _| {
        head(out, "200 OK", Some(1024));
        for part in slow.chunks(16) {
            if out.write_all(part).and_then(|()| out.flush()).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    assert!(matches!(&result, Err(Failure::Stalled(why)) if why.ends_with("in 1 s")), "{result:?}");
}

#[test]
fn the_players_cancel_ends_a_waiting_download() {
    let bytes = payload();
    let pin = pin_of(&bytes);
    let site = serve(|out, _| {
        head(out, "200 OK", Some(1024));
        let _ = out.flush();
        std::thread::sleep(Duration::from_secs(2));
    });
    let dir = std::env::temp_dir().join(format!("ssx-tu-cancel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let watch = Arc::new(Watch::default());
    let (net, seen) = (site.net.clone(), watch.clone());
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        seen.stopped.store(true, Ordering::SeqCst);
        net.stop();
    });
    let long = Times { idle: Duration::from_secs(20), ..times() };
    let began = Instant::now();
    let result = fetch(&site.net, &site.url, &pin, &dir.join(pin.name), &watch, long);
    assert_eq!(result, Err(Failure::Stopped));
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
    stopper.join().unwrap();
    site.server.join().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_intake_decides_and_the_staging_folder_goes() {
    let bytes = payload();
    let pin = pin_of(&bytes);
    let body = bytes.clone();
    let site = serve(move |out, _| {
        head(out, "200 OK", Some(body.len()));
        out.write_all(&body).unwrap();
    });
    let app = std::env::temp_dir().join(format!("ssx-tu-intake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&app);
    let places = Places { dlc_root: app.join("DLC"), tu_root: app.join("DLC/Title Updates"), big_root: None };
    let watch = Watch::default();
    let result = fetch_and_install(&site.net, &site.url, &pin, &places, &watch, times());
    site.server.join().unwrap();
    assert!(matches!(&result, Err(Failure::Install(why)) if why.contains("not a zip archive")), "{result:?}");
    assert!(watch.installing());
    let left: Vec<_> = std::fs::read_dir(&places.tu_root).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
    std::fs::remove_dir_all(&app).unwrap();
}

#[test]
fn the_pin_is_the_checked_copy() {
    assert_eq!((TU_3_02.size, TU_3_02.name), (9_318_400, "tu00000002_00000000"));
    assert_eq!(TU_3_02.sha256[..4], [0x26, 0x20, 0xd8, 0x42]);
    assert_eq!(TU_3_02.sha256[28..], [0xd3, 0x4c, 0x36, 0x86]);
    assert_eq!(TU_3_02.content_id[..2], [0x17, 0x77]);
    assert_eq!(TU_3_02.content_id[18..], [0x5D, 0x98]);
    let url = Url::parse(SOURCE).unwrap();
    assert!(Addresses::Https.allow(&url));
    assert_eq!((url.host_str(), url.query()), (Some("xboxunity.net"), Some("tuid=22466")));
}
