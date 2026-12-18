use std::collections::BTreeMap;
use std::io::{self, BufRead as _, BufReader, Cursor, Read, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use url::Url;

use crate::fetch::{MAX_REDIRECTS, Reply, Time, Transport, Trouble, redirected};
use crate::pointer::Addresses;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Serve {
    File(Vec<u8>),
    Whole(Vec<u8>),
    Cut(Vec<u8>, usize),
    CutSilently(Vec<u8>, usize),
    Shifted(Vec<u8>),
    Endless,
    Trickle,
    Silent,
    Redirect(String),
    Status(u16),
    Gzip(Vec<u8>),
    Date,
}

#[derive(Default)]
struct Inner {
    paths: Mutex<BTreeMap<String, Serve>>,
    asked: Mutex<Vec<String>>,
    blocked: Mutex<Vec<String>>,
    over: AtomicBool,
}

#[derive(Clone, Default)]
pub struct Site(Arc<Inner>);

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Site {
    pub fn put(&self, at: impl Into<String>, serve: Serve) {
        locked(&self.0.paths).insert(at.into(), serve);
    }

    pub fn remove(&self, at: &str) {
        locked(&self.0.paths).remove(at);
    }

    pub fn block(&self, host: &str, blocked: bool) {
        let mut hosts = locked(&self.0.blocked);
        hosts.retain(|h| h != host);
        if blocked {
            hosts.push(host.to_owned());
        }
    }

    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *locked(&self.0.asked))
    }

    fn serve(&self, at: &str, from: u64) -> Option<Serve> {
        locked(&self.0.asked).push(format!("{at} {from}"));
        let host = at.split('/').next().unwrap_or_default();
        if locked(&self.0.blocked).iter().any(|h| h == host) {
            return None;
        }
        Some(locked(&self.0.paths).get(at).cloned().unwrap_or(Serve::Status(404)))
    }
}

struct Sent {
    status: u16,
    length: Option<u64>,
    start: Option<u64>,
    headers: Vec<(&'static str, String)>,
    bytes: Vec<u8>,
    then: Then,
}

enum Then {
    End,
    Endless,
    Trickle,
    Silent,
}

fn answer(serve: Serve, from: u64) -> Sent {
    let sent =
        |status, length, start, bytes| Sent { status, length, start, headers: Vec::new(), bytes, then: Then::End };
    let part = |bytes: Vec<u8>, skip: u64| {
        let start = usize::try_from(from + skip).unwrap_or(usize::MAX).min(bytes.len());
        let rest = bytes[start..].to_vec();
        match from {
            0 if skip == 0 => sent(200, Some(rest.len() as u64), None, rest),
            _ => sent(206, Some(rest.len() as u64), Some(from + skip), rest),
        }
    };
    match serve {
        Serve::File(bytes) => part(bytes, 0),
        Serve::Shifted(bytes) => part(bytes, u64::from(from > 0)),
        Serve::Whole(bytes) => sent(200, Some(bytes.len() as u64), None, bytes),
        Serve::Cut(bytes, at) => {
            let mut sent = part(bytes, 0);
            sent.bytes.truncate(at.saturating_sub(from as usize));
            sent
        }
        Serve::CutSilently(bytes, at) => {
            let mut sent = part(bytes, 0);
            sent.bytes.truncate(at.saturating_sub(from as usize));
            sent.length = None;
            sent
        }
        Serve::Endless => Sent { then: Then::Endless, ..sent(200, None, None, Vec::new()) },
        Serve::Trickle => Sent { then: Then::Trickle, ..sent(200, None, None, Vec::new()) },
        Serve::Silent => Sent { then: Then::Silent, ..sent(200, None, None, Vec::new()) },
        Serve::Redirect(to) => Sent { headers: vec![("Location", to)], ..sent(302, Some(0), None, Vec::new()) },
        Serve::Status(status) => sent(status, Some(0), None, Vec::new()),
        Serve::Gzip(bytes) => Sent {
            headers: vec![("Content-Encoding", "gzip".into())],
            ..sent(200, Some(bytes.len() as u64), None, bytes)
        },
        Serve::Date => sent(495, Some(0), None, Vec::new()),
    }
}

impl Transport for Site {
    fn get(&self, url: &Url, from: u64, _: Time) -> Result<Reply, Trouble> {
        let other = |why: &str| Err(Trouble::Other(why.to_owned()));
        let mut url = url.clone();
        let mut redirects = 0;
        let serve = loop {
            let at = format!("{}{}", url.host_str().unwrap_or_default(), url.path());
            match self.serve(&at, from) {
                None => return other("no connection"),
                Some(Serve::Date) => return Err(Trouble::Date("the certificate has ended".into())),
                Some(Serve::Gzip(_)) => return other("an encoding that was not asked for"),
                Some(Serve::Redirect(_)) if redirects == MAX_REDIRECTS => return other("too many redirects"),
                Some(Serve::Redirect(to)) => {
                    url = redirected(&url, &to, Addresses::HttpsOrThisPc)?;
                    redirects += 1;
                }
                Some(serve) => break serve,
            }
        };
        let sent = answer(serve, from);
        let body: Box<dyn Read + Send> = match sent.then {
            Then::End => Box::new(Cursor::new(sent.bytes)),
            Then::Endless => Box::new(io::repeat(b'x')),
            Then::Trickle => Box::new(Drops),
            Then::Silent => Box::new(Nothing),
        };
        Ok(Reply { status: sent.status, length: sent.length, start: sent.start, body })
    }
}

struct Drops;

impl Read for Drops {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        to[..1].fill(b'x');
        Ok(1)
    }
}

struct Nothing;

impl Read for Nothing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::TimedOut.into())
    }
}

pub struct Server {
    port: u16,
    site: Site,
}

impl Server {
    pub fn start(site: Site) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let here = site.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if here.0.over.load(Ordering::Relaxed) {
                    break;
                }
                let site = here.clone();
                std::thread::spawn(move || {
                    let _ = talk(&site, stream);
                });
            }
        });
        Ok(Self { port, site })
    }

    pub fn address(&self, host: &str) -> String {
        format!("http://127.0.0.1:{}/{host}", self.port)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.site.0.over.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn talk(site: &Site, mut stream: TcpStream) -> io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).take(64 * 1024).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let path = request.split(' ').nth(1).unwrap_or_default().trim_start_matches('/').to_owned();
    let mut from = 0;
    for line in lines.by_ref() {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            from = value.trim().trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap_or(0);
        }
    }
    let Some(serve) = site.serve(&path, from) else { return Ok(()) };
    let sent = answer(serve, from);
    let mut head = format!("HTTP/1.1 {} Test\r\nConnection: close\r\n", sent.status);
    for (name, value) in &sent.headers {
        head += &format!("{name}: {value}\r\n");
    }
    if let Some(length) = sent.length {
        head += &format!("Content-Length: {length}\r\n");
    }
    if let Some(start) = sent.start {
        let length = sent.length.unwrap_or(sent.bytes.len() as u64);
        let (end, total) = ((start + length).saturating_sub(1), start + length);
        head += &format!("Content-Range: bytes {start}-{end}/{total}\r\n");
    }
    stream.write_all(format!("{head}\r\n").as_bytes())?;
    stream.write_all(&sent.bytes)?;
    let over = || site.0.over.load(Ordering::Relaxed);
    match sent.then {
        Then::End => {}
        Then::Endless => {
            while !over() {
                stream.write_all(&[b'x'; 64 * 1024])?;
            }
        }
        Then::Trickle | Then::Silent => {
            while !over() {
                if matches!(sent.then, Then::Trickle) {
                    stream.write_all(b"x")?;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    stream.flush()
}
