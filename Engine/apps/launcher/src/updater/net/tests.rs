use std::io::Write as _;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use ssx_update::fetch::{Times, document};
use ssx_update::judge::Answer;
use ssx_update::testkit::hostile::{self, Scene, Then};
use ssx_update::testkit::publisher::Publisher;
use ssx_update::testkit::site::{Serve, Server, Site};
use ureq::tls::{Certificate, RootCerts};

use super::*;

const SHORT: Duration = Duration::from_secs(2);

fn web() -> Web {
    Web::new(Addresses::HttpsOrThisPc).unwrap()
}

fn served() -> (Publisher, Site) {
    let site = Site::default();
    let server = Server::start(site.clone()).unwrap();
    (Publisher::at(site.clone(), move |host| server.address(host)), site)
}

#[test]
fn every_hostile_case_over_a_socket() {
    let times = Times { pointer: SHORT, list: SHORT, pace: SHORT };
    let (left, lines) = (Mutex::new(hostile::cases()), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                let next = || left.lock().unwrap().pop();
                while let Some(case) = next() {
                    let scene = Scene::new(served().0);
                    let began = Instant::now();
                    let (then, why) = case.run(&scene, &web(), times);
                    let took = began.elapsed();
                    assert!(took < Duration::from_secs(60), "{}: {took:?}", case.name);
                    lines.lock().unwrap().push((case.name, case.then, then, took, why));
                }
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort_by_key(|(name, ..)| *name);
    for (name, _, then, took, why) in &lines {
        ssx_core::println!("{name:60} {then:?} after {:.1} s: {why}", took.as_secs_f32());
    }
    assert!(lines.iter().any(|(_, _, then, ..)| *then == Then::Installed));
    let wrong: Vec<_> = lines.iter().filter(|(_, should, then, ..)| should != then).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_part_is_asked_for_and_a_waiting_request_can_be_ended() {
    let (publisher, site) = served();
    let url = |at: &str| Url::parse(&publisher.url(at)).unwrap();
    site.put("a.test/file", Serve::File(b"0123456789".to_vec()));
    let mut reply = web().get(&url("a.test/file"), 4, Time::Flowing(SHORT)).unwrap();
    assert_eq!((reply.status, reply.length, reply.start), (206, Some(6), Some(4)));
    let mut rest = String::new();
    reply.body.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "456789");
    site.put("a.test/silent", Serve::Silent);
    let (web, began) = (web(), Instant::now());
    let waits = {
        let (web, url) = (web.clone(), url("a.test/silent"));
        std::thread::spawn(move || document(&web, &url, 10, Duration::from_secs(60)))
    };
    std::thread::sleep(Duration::from_millis(300));
    web.stop();
    assert!(matches!(waits.join().unwrap(), Answer::Failed(_)));
    assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    assert!(web.get(&url("a.test/file"), 0, Time::Within(SHORT)).is_err(), "it is over for good");
}

#[test]
fn addresses_are_https() {
    let (publisher, site) = served();
    site.put("a.test/file", Serve::File(b"x".to_vec()));
    let released = Web::new(Addresses::Https).unwrap();
    let url = Url::parse(&publisher.url("a.test/file")).unwrap();
    assert!(matches!(released.get(&url, 0, Time::Within(SHORT)), Err(Trouble::Other(_))));
    assert!(site.asked().is_empty(), "not even asked");
    assert_eq!(range_start("bytes 100-199/200"), Some(100));
    for text in ["", "bytes", "bytes */200", "bytes -5-9/10", "100-199/200", "bytes 99999999999999999999999-1/2"] {
        assert_eq!(range_start(text), None, "{text}");
    }
}

#[test]
fn a_certificate_refused_for_its_dates_is_told_apart() {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, date_time_ymd};
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_der = ca.self_signed(&ca_key).unwrap().der().to_vec();
    let issuer = Issuer::new(ca, ca_key);
    let ask = |from: i32, to: i32, trusted: bool| {
        let key = KeyPair::generate().unwrap();
        let mut leaf = CertificateParams::new(vec!["127.0.0.1".to_owned()]).unwrap();
        (leaf.not_before, leaf.not_after) = (date_time_ymd(from, 1, 1), date_time_ymd(to, 1, 1));
        let leaf = leaf.signed_by(&key, &issuer).unwrap().der().clone();
        let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let _ = rustls::crypto::ring::default_provider().install_default();
        let config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(vec![leaf], key).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = Url::parse(&format!("https://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut tls = rustls::Stream::new(&mut tls, &mut stream);
            let mut request = [0; 4096];
            if tls.read(&mut request).is_ok() {
                let _ = tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
                let _ = tls.flush();
            }
        });
        let roots = if trusted { vec![Certificate::from_der(&ca_der).to_owned()] } else { Vec::new() };
        let tls = TlsConfig::builder().root_certs(RootCerts::Specific(Arc::new(roots))).build();
        let answer = document(&Web::with(Addresses::Https, tls), &url, 10, Duration::from_secs(10));
        server.join().unwrap();
        answer
    };
    assert_eq!(ask(2020, 2100, true), Answer::File(b"ok".to_vec()));
    assert!(matches!(ask(2020, 2021, true), Answer::Date(_)), "its time is over");
    assert!(matches!(ask(2098, 2099, true), Answer::Date(_)), "not begun");
    assert!(matches!(ask(2020, 2100, false), Answer::Failed(_)), "nobody vouches for it");
}
