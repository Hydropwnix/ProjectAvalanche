use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ssx_update::fetch::{MAX_REDIRECTS, Reply, Time, Transport, Trouble, redirected};
use ssx_update::pointer::Addresses;
use ureq::Agent;
use ureq::http::{HeaderMap, Response, header};
use ureq::tls::TlsConfig;
use url::Url;

use crate::update::github;

const CONNECT: Duration = Duration::from_secs(10);
const MAX_HEADERS: usize = 16 * 1024;

#[derive(Clone)]
pub struct Web {
    agent: Agent,
    addresses: Addresses,
    over: Arc<AtomicBool>,
}

struct Body<R> {
    bytes: R,
    over: Arc<AtomicBool>,
}

impl<R: Read> Read for Body<R> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let read = self.bytes.read(to)?;
        if read == 0 && !to.is_empty() && self.over.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        Ok(read)
    }
}

impl Web {
    pub fn new(addresses: Addresses) -> Result<Self, String> {
        Ok(Self::with(addresses, github::tls()?))
    }

    pub(crate) fn with(addresses: Addresses, tls: TlsConfig) -> Self {
        let agent: Agent = Agent::config_builder()
            .timeout_connect(Some(CONNECT))
            .timeout_resolve(Some(CONNECT))
            .max_response_header_size(MAX_HEADERS)
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .user_agent(github::user_agent())
            .accept_encoding("identity")
            .tls_config(tls)
            .build()
            .into();
        Self { agent, addresses, over: Arc::default() }
    }

    pub fn stop(&self) {
        self.over.store(true, Ordering::SeqCst);
        self.agent.clone().shutdown();
    }

    fn ask(&self, url: &Url, from: u64, time: Time, began: Instant) -> Result<Response<ureq::Body>, Trouble> {
        let mut request = self.agent.get(url.as_str());
        if from > 0 {
            request = request.header(header::RANGE, format!("bytes={from}-"));
        }
        let request = match time {
            Time::Within(all) => {
                let left = all.saturating_sub(began.elapsed()).max(Duration::from_millis(1));
                request.config().timeout_global(Some(left)).build()
            }
            Time::Flowing(pause) => {
                request.config().timeout_per_read(Some(pause)).timeout_recv_response(Some(pause)).build()
            }
        };
        request.call().map_err(trouble)
    }
}

impl Transport for Web {
    fn get(&self, url: &Url, from: u64, time: Time) -> Result<Reply, Trouble> {
        let (mut url, began) = (url.clone(), Instant::now());
        let mut redirects = 0;
        loop {
            if !self.addresses.allow(&url) {
                return Err(Trouble::Other("an address the launcher does not ask".into()));
            }
            let response = self.ask(&url, from, time, began)?;
            let status = response.status().as_u16();
            let headers = response.headers();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if redirects == MAX_REDIRECTS {
                    return Err(Trouble::Other("too many redirects".into()));
                }
                redirects += 1;
                url = redirected(&url, text(headers, header::LOCATION).unwrap_or_default(), self.addresses)?;
                continue;
            }
            if headers.contains_key(header::CONTENT_ENCODING)
                && text(headers, header::CONTENT_ENCODING) != Some("identity")
            {
                return Err(Trouble::Other("an encoding that was not asked for".into()));
            }
            let length = text(headers, header::CONTENT_LENGTH).and_then(number);
            let start = text(headers, header::CONTENT_RANGE).and_then(range_start);
            let body: Box<dyn Read + Send> =
                Box::new(Body { bytes: response.into_body().into_reader(), over: self.over.clone() });
            return Ok(Reply { status, length, start, body });
        }
    }
}

fn text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok()
}

fn number(text: &str) -> Option<u64> {
    (text.len() < 20 && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok())?
}

fn range_start(text: &str) -> Option<u64> {
    number(text.strip_prefix("bytes ")?.split_once('-')?.0)
}

fn trouble(error: ureq::Error) -> Trouble {
    use rustls::CertificateError::{Expired, ExpiredContext, NotValidYet, NotValidYetContext};
    let tls = match &error {
        ureq::Error::Rustls(tls) => Some(tls),
        ureq::Error::Io(io) => io.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()),
        _ => None,
    };
    let by_date = |tls: &rustls::Error| match tls {
        rustls::Error::InvalidCertificate(why) => {
            matches!(why, Expired | ExpiredContext { .. } | NotValidYet | NotValidYetContext { .. })
        }
        _ => false,
    };
    match tls.is_some_and(by_date) {
        true => Trouble::Date(error.to_string()),
        false => Trouble::Other(error.to_string()),
    }
}

#[cfg(test)]
mod tests;
