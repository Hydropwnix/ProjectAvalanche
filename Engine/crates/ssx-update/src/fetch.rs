use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use url::Url;

use crate::disk::{Found, Patient, hash, look, named};
use crate::error::Error;
use crate::judge::Answer;
use crate::list::Object;
use crate::pointer::{Addresses, Base};
use crate::signed::MAX_BLOCK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub pointer: Duration,
    pub list: Duration,
    pub pace: Duration,
}

impl Default for Times {
    fn default() -> Self {
        let seconds = Duration::from_secs;
        Self { pointer: seconds(20), list: seconds(60), pace: seconds(60) }
    }
}

const PACE: u64 = 64 * 1024;
pub const MAX_REDIRECTS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Time {
    Within(Duration),
    Flowing(Duration),
}

pub struct Reply {
    pub status: u16,
    pub length: Option<u64>,
    pub start: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Date(String),
    Other(String),
}

pub trait Transport: Sync {
    fn get(&self, url: &Url, from: u64, time: Time) -> Result<Reply, Trouble>;
}

pub fn redirected(url: &Url, location: &str, addresses: Addresses) -> Result<Url, Trouble> {
    let to = url.join(location).ok().filter(|to| addresses.allow(to));
    to.ok_or_else(|| Trouble::Other("sent to an address the launcher does not ask".into()))
}

pub fn from_roots(net: &dyn Transport, roots: &[Url], path: &str, limit: usize, within: Duration) -> Vec<Answer> {
    let ask = |root: &Url| match Url::parse(&format!("{}/{path}", root.as_str().trim_end_matches('/'))) {
        Ok(url) => document(net, &url, limit + MAX_BLOCK, within),
        Err(e) => Answer::Failed(e.to_string()),
    };
    std::thread::scope(|scope| {
        let asked: Vec<_> = roots.iter().map(|root| scope.spawn(|| ask(root))).collect();
        let answer = |thread: std::thread::ScopedJoinHandle<'_, Answer>| {
            thread.join().unwrap_or_else(|_| Answer::Failed("the request failed".into()))
        };
        asked.into_iter().map(answer).collect()
    })
}

pub fn document(net: &dyn Transport, url: &Url, limit: usize, within: Duration) -> Answer {
    let reply = match net.get(url, 0, Time::Within(within)) {
        Ok(reply) => reply,
        Err(Trouble::Date(why)) => return Answer::Date(why),
        Err(Trouble::Other(why)) => return Answer::Failed(why),
    };
    match reply.status {
        200 => {}
        404 => return Answer::Missing,
        other => return Answer::Failed(format!("the server answered HTTP {other}")),
    }
    let mut bytes = Vec::new();
    if let Err(e) = reply.body.take(limit as u64 + 1).read_to_end(&mut bytes) {
        return Answer::Failed(e.to_string());
    }
    if bytes.len() > limit {
        return Answer::Failed(format!("larger than {limit} bytes"));
    }
    if reply.length.is_some_and(|length| length != bytes.len() as u64) {
        return Answer::Failed("the answer was cut short".into());
    }
    Answer::File(bytes)
}

pub trait Watch {
    fn stopped(&self) -> bool;
    fn received(&self, bytes: u64);
    fn lost(&self, bytes: u64);
}

#[derive(Clone, Copy)]
pub struct Objects<'a> {
    pub net: &'a dyn Transport,
    pub bases: &'a [Base],
    pub build: u16,
    pub folder: &'a Path,
    pub disk: Patient<'a>,
    pub watch: &'a dyn Watch,
    pub pace: Duration,
    pub clock: &'a (dyn Fn() -> Instant + Sync),
}

enum Tried {
    Whole,
    Part(String),
    Wrong(String),
}

impl Objects<'_> {
    pub fn fetch(&self, object: &Object) -> Result<PathBuf, Error> {
        let whole = self.folder.join(object.name());
        let part = self.folder.join(format!("{}.part", object.name()));
        match look(&whole)? {
            Found::File(size) if size == object.size && hash(&whole)? == Some(object.hash) => {
                self.watch.received(size);
                return Ok(whole);
            }
            Found::Nothing => {}
            _ => self.disk.remove_tree(&whole)?,
        }
        if !matches!(look(&part)?, Found::File(_) | Found::Nothing) {
            self.disk.remove_tree(&part)?;
        }
        self.watch.received(size_of(&part)?.min(object.size));
        let mut tries = Vec::new();
        let mut asked_for_all = vec![false; self.bases.len()];
        for again in [false, true] {
            for (base, asked) in self.bases.iter().zip(&mut asked_for_all) {
                if *asked || (again && size_of(&part)? > 0) {
                    continue;
                }
                let wrong = match self.ask(base, object, &part, asked)? {
                    Tried::Whole if hash(&part)? == Some(object.hash) => {
                        self.disk.run(|f| f.move_new(&part, &whole))?;
                        return Ok(whole);
                    }
                    Tried::Whole => "other bytes than the build list's".to_owned(),
                    Tried::Part(why) => {
                        tries.push(format!("{}: {why}", shown(base)));
                        continue;
                    }
                    Tried::Wrong(why) => why,
                };
                tries.push(format!("{}: {wrong}", shown(base)));
                self.watch.lost(size_of(&part)?.min(object.size));
                self.disk.run(|f| f.remove(&part))?;
            }
        }
        Err(Error::Download { object: object.name(), tries })
    }

    fn ask(&self, base: &Base, object: &Object, part: &Path, asked_for_all: &mut bool) -> Result<Tried, Error> {
        let mut from = size_of(part)?;
        if from > object.size {
            return Ok(Tried::Wrong("more bytes than the build list says".into()));
        }
        if from == object.size && from > 0 {
            return Ok(Tried::Whole);
        }
        let failed = |why: String| Ok(Tried::Part(why));
        *asked_for_all |= from == 0;
        let Some(url) = base.object(self.build, &object.name()) else { return failed("no address".into()) };
        let reply = match self.net.get(&url, from, Time::Flowing(self.pace)) {
            Ok(reply) => reply,
            Err(Trouble::Date(why) | Trouble::Other(why)) => return failed(why),
        };
        match reply.status {
            200 if from > 0 => {
                self.watch.lost(from);
                (from, *asked_for_all) = (0, true);
            }
            200 => {}
            206 if reply.start == Some(from) => {}
            206 => return failed("an answer that begins elsewhere".into()),
            other => return failed(format!("HTTP {other}")),
        }
        if reply.length.is_some_and(|length| length != object.size - from) {
            return failed("a file of another size".into());
        }
        let mut to = OpenOptions::new().create(true).write(true).truncate(false).open(part);
        let mut to = to.as_mut().map_err(|e| named(part, io::Error::new(e.kind(), e.to_string())))?;
        to.set_len(from).map_err(|e| named(part, e))?;
        io::Seek::seek(&mut to, io::SeekFrom::Start(from)).map_err(|e| named(part, e))?;
        let ended = self.receive(reply.body, to, part, object.size - from)?;
        to.sync_all().map_err(|e| named(part, e))?;
        Ok(ended)
    }

    fn receive(&self, mut body: Box<dyn Read + Send>, to: &mut File, part: &Path, size: u64) -> Result<Tried, Error> {
        let (mut left, mut buffer) = (size, vec![0; 64 * 1024]);
        let (mut since, mut here) = ((self.clock)(), 0);
        loop {
            if self.watch.stopped() {
                return Err(Error::Stopped);
            }
            let read = match body.read(&mut buffer) {
                Ok(0) if left == 0 => return Ok(Tried::Whole),
                Ok(0) => return Ok(Tried::Part("the connection ended early".into())),
                Ok(read) => read,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) if self.watch.stopped() => return Err(Error::Stopped),
                Err(e) => return Ok(Tried::Part(e.to_string())),
            };
            if read as u64 > left {
                return Ok(Tried::Wrong("more bytes than the build list says".into()));
            }
            to.write_all(&buffer[..read]).map_err(|e| named(part, e))?;
            left -= read as u64;
            here += read as u64;
            self.watch.received(read as u64);
            let now = (self.clock)();
            if now.duration_since(since) >= self.pace {
                if here < PACE {
                    return Ok(Tried::Part("too slow".into()));
                }
                (since, here) = (now, 0);
            }
        }
    }
}

fn size_of(path: &Path) -> io::Result<u64> {
    Ok(match look(path)? {
        Found::File(size) => size,
        _ => 0,
    })
}

fn shown(base: &Base) -> String {
    base.object(0, "").and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default()
}

#[cfg(test)]
mod tests;
