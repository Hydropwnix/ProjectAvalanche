// PORT(choice): the port's transport is HTTP, where a connection's next request waits for the answer to the one before.
// The console's one Blaze connection waited for nothing: each request went to the socket as the game sent it, with a
// message number (hub+0x284, wrapping at 0x100000) its reply was matched by (the sender 0x82BF1FE0, title update 3.02's
// 0x82BC3288). A batch keeps that connection's order and its independent answers, at one round trip for everything
// that waited; the message number is the record's place.

use std::fmt;

use crate::Endpoint;
use crate::notifications::MAX_PUSHED_BYTES;

pub const PATH: &str = "/v1/batch";
pub const CONTENT_TYPE: &str = "application/octet-stream";
pub const MAX_BYTES: usize = 0x4_0000;
// PORT(choice): 1024, above what an account may send at once (the service's `limits.per_account`, a burst of 841), so a
// client is never held back by it: what waits beyond it goes with the next batch. It bounds what one body of tiny
// entries costs the service (a refusal is written for each). The console's connection had no count.
pub const MAX_ENTRIES: usize = 1024;
pub const MAX_PATH: usize = 256;
const MAX_HEAD: usize = MAX_PATH + 1 + 6 + 1 + 39 + 1;
pub const MAX_RECORD_HEAD: usize = 3 + 1 + 5 + 1 + 7 + 1 + 7 + 1;
const MAX_RETRY_AFTER: u64 = 86_400;

pub fn ends(path: &str) -> bool {
    path == crate::authentication::Logout::PATH
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    pub path: &'a str,
    pub frame: Option<&'a str>,
    pub body: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Malformed {
    TooLarge,
    Empty,
    TooMany,
    Head(usize),
    Short(usize),
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "a batch of more than {MAX_BYTES} bytes"),
            Self::Empty => write!(f, "a batch without a request"),
            Self::TooMany => write!(f, "a batch of more than {MAX_ENTRIES} requests"),
            Self::Head(at) => write!(f, "request {at} of the batch: its head does not read"),
            Self::Short(at) => write!(f, "request {at} of the batch: its body is shorter than its head says"),
        }
    }
}

impl std::error::Error for Malformed {}

fn number(digits: &[u8], most: usize) -> Option<usize> {
    let plain = !digits.is_empty()
        && digits.len() <= most
        && digits.iter().all(u8::is_ascii_digit)
        && (digits.len() == 1 || digits[0] != b'0');
    std::str::from_utf8(digits).ok().filter(|_| plain)?.parse().ok()
}

fn head(path: &str, frame: Option<&str>, body: usize) -> String {
    match frame {
        Some(frame) => format!("{path} {body} {frame}\n"),
        None => format!("{path} {body}\n"),
    }
}

pub fn entry_bytes(path: &str, frame: Option<&str>, body: usize) -> usize {
    head(path, frame, body).len() + body
}

pub fn write_entry(batch: &mut Vec<u8>, path: &str, frame: Option<&str>, body: &[u8]) {
    batch.extend_from_slice(head(path, frame, body.len()).as_bytes());
    batch.extend_from_slice(body);
}

pub fn read_entries(mut batch: &[u8]) -> Result<Vec<Entry<'_>>, Malformed> {
    if batch.len() > MAX_BYTES {
        return Err(Malformed::TooLarge);
    }
    let mut entries = Vec::new();
    while !batch.is_empty() {
        let at = entries.len();
        if at == MAX_ENTRIES {
            return Err(Malformed::TooMany);
        }
        let end = batch.iter().take(MAX_HEAD).position(|b| *b == b'\n').ok_or(Malformed::Head(at))?;
        let (path, length, frame) = read_head(&batch[..end]).ok_or(Malformed::Head(at))?;
        let rest = &batch[end + 1..];
        let body = rest.get(..length).ok_or(Malformed::Short(at))?;
        entries.push(Entry { path, frame, body });
        batch = &rest[length..];
    }
    if entries.is_empty() { Err(Malformed::Empty) } else { Ok(entries) }
}

fn read_head(line: &[u8]) -> Option<(&str, usize, Option<&str>)> {
    let line = std::str::from_utf8(line).ok().filter(|l| l.bytes().all(|b| (b' '..=b'~').contains(&b)))?;
    let mut parts = line.splitn(3, ' ');
    let (path, length, frame) = (parts.next()?, parts.next()?, parts.next());
    if path.is_empty() || path.len() > MAX_PATH || frame.is_some_and(str::is_empty) {
        return None;
    }
    Some((path, number(length.as_bytes(), 6)?, frame))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub pushed: usize,
    pub body: usize,
}

impl Record {
    pub fn head(&self) -> String {
        let wait = self.retry_after.map_or(0, |secs| secs.clamp(1, MAX_RETRY_AFTER));
        format!("{} {wait} {} {}\n", self.status, self.pushed, self.body)
    }

    pub fn parse(line: &[u8]) -> Option<Self> {
        let mut parts = line.split(|b| *b == b' ');
        let (status, wait, pushed, body) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let status = number(status, 3).and_then(|n| u16::try_from(n).ok()).filter(|n| (200..600).contains(n))?;
        let wait = u64::try_from(number(wait, 5)?).ok().filter(|secs| *secs <= MAX_RETRY_AFTER)?;
        let pushed = number(pushed, 7).filter(|n| *n <= MAX_PUSHED_BYTES)?;
        Some(Self { status, retry_after: (wait > 0).then_some(wait), pushed, body: number(body, 7)? })
    }
}
