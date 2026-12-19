use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;
use sha2::{Digest as _, Sha256};
use url::Url;

use super::feed::{self, Entry, FeedChannel, Origin};
use super::{News, Post};
use crate::art::image::Picture;
use crate::ui::picture::Mips;

// PORT(choice): the reader's times and limits of the approved design: at most every 3 hours while open, 5 s to connect
// and 15 s in all, a picture of at most 2 MB and 2048 × 2048; the answer's headers at most 16 KiB (as the updater's
// agent), a validator (ETag, Last-Modified) of at most 256 printable characters. The console had no launcher.
pub const EVERY: Duration = Duration::from_secs(3 * 3600);
const CONNECT: Duration = Duration::from_secs(5);
const TOTAL: Duration = Duration::from_secs(15);
pub const MAX_IMAGE_BYTES: u64 = 2_000_000;
pub const MAX_IMAGE_SIDE: usize = 2048;
const MAX_HEADERS: usize = 16 << 10;
const MAX_VALIDATOR: usize = 256;
const MAX_META: u64 = 4096;

pub type Loaded = (News, HashMap<u64, Mips>);

#[derive(Clone, Debug)]
pub struct Place {
    pub feed: Url,
    pub origin: Origin,
    pub cache: PathBuf,
    pub channel: FeedChannel,
}

impl Place {
    pub fn website(app_dir: &Path, screenshot: bool) -> Option<Self> {
        let address = feed_address();
        // PORT(choice): a `--screenshot` run (the launcher's unattended checks) asks the website for nothing: its
        // pictures must not change with the website's posts; a test build's local feed (`SSX_NEWS_TEST_FEED`) is still
        // read. The console had no launcher.
        if screenshot && address == feed::FEED_URL {
            return None;
        }
        let feed = Url::parse(&address).ok()?;
        let origin = Origin::of(&feed)?;
        let channel = FeedChannel::of_version(ssx_core::build::VERSION);
        Some(Self { feed, origin, cache: app_dir.join("LauncherCache").join("news"), channel })
    }
}

#[cfg(not(ssx_update_test_server))]
fn feed_address() -> String {
    feed::FEED_URL.to_owned()
}

#[cfg(ssx_update_test_server)]
fn feed_address() -> String {
    match std::env::var("SSX_NEWS_TEST_FEED") {
        Ok(url) if url.starts_with("http://127.0.0.1:") => url,
        _ => feed::FEED_URL.to_owned(),
    }
}

#[derive(Default)]
pub struct Reader {
    place: Option<Place>,
    receive: Option<Receiver<Loaded>>,
    began: Option<Instant>,
}

impl Reader {
    pub fn new(place: Option<Place>) -> Self {
        Self { place, receive: None, began: None }
    }

    pub fn busy(&self) -> bool {
        self.receive.is_some()
    }

    pub fn poll(&mut self, ctx: &egui::Context, on: bool) -> Option<Loaded> {
        let mut got = None;
        if let Some(receive) = &self.receive {
            loop {
                match receive.try_recv() {
                    Ok(loaded) => got = Some(loaded),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.receive = None;
                        break;
                    }
                }
            }
        }
        let due = self.began.is_none_or(|at| at.elapsed() >= EVERY);
        if on
            && due
            && self.receive.is_none()
            && let Some(place) = self.place.clone()
        {
            let (send, receive) = std::sync::mpsc::channel();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                read(&place, &send);
                ctx2.request_repaint();
            });
            (self.receive, self.began) = (Some(receive), Some(Instant::now()));
        }
        if on && let Some(at) = self.began {
            ctx.request_repaint_after(EVERY.saturating_sub(at.elapsed()));
        }
        got
    }
}

#[derive(Debug)]
pub enum Answer {
    New { body: Vec<u8>, etag: Option<String>, modified: Option<String> },
    Same,
    Gone,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Meta {
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    modified: Option<String>,
}

fn validator(value: Option<&str>) -> Option<String> {
    value
        .filter(|v| !v.is_empty() && v.len() <= MAX_VALIDATOR && v.bytes().all(|b| (0x20..0x7f).contains(&b)))
        .map(String::from)
}

fn agent() -> Result<ureq::Agent, String> {
    let tls = crate::update::github::tls()?;
    Ok(ureq::Agent::config_builder()
        .timeout_global(Some(TOTAL))
        .timeout_connect(Some(CONNECT))
        .max_response_header_size(MAX_HEADERS)
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .user_agent(crate::update::github::user_agent())
        .tls_config(tls)
        .build()
        .into())
}

fn ask(agent: &ureq::Agent, url: &Url, meta: &Meta) -> Result<Answer, String> {
    let mut request = agent.get(url.as_str()).header("Accept", "application/feed+json, application/json");
    if let Some(etag) = &meta.etag {
        request = request.header("If-None-Match", etag);
    }
    if let Some(modified) = &meta.modified {
        request = request.header("If-Modified-Since", modified);
    }
    let mut response = request.call().map_err(|e| format!("the feed could not be fetched: {e}"))?;
    let header = |name: &str| validator(response.headers().get(name).and_then(|v| v.to_str().ok()));
    let (etag, modified) = (header("etag"), header("last-modified"));
    match response.status().as_u16() {
        200 => {
            let body = capped(response.body_mut(), feed::MAX_FEED_BYTES)?;
            Ok(Answer::New { body, etag, modified })
        }
        304 => Ok(Answer::Same),
        404 | 410 => Ok(Answer::Gone),
        status @ 301..=308 => Err(format!("the feed moved (HTTP {status}); the launcher follows no redirect")),
        status => Err(format!("the website answered HTTP {status}")),
    }
}

fn capped(body: &mut ureq::Body, max: u64) -> Result<Vec<u8>, String> {
    let bytes =
        body.with_config().limit(max + 1).read_to_vec().map_err(|e| format!("the answer does not read: {e}"))?;
    if bytes.len() as u64 > max {
        return Err(format!("the answer is larger than {max} bytes"));
    }
    Ok(bytes)
}

fn fetch_still(agent: &ureq::Agent, url: &Url) -> Result<Vec<u8>, String> {
    let mut response = agent.get(url.as_str()).call().map_err(|e| format!("{url}: {e}"))?;
    match response.status().as_u16() {
        200 => capped(response.body_mut(), MAX_IMAGE_BYTES).map_err(|e| format!("{url}: {e}")),
        status => Err(format!("{url}: HTTP {status}")),
    }
}

fn cached(path: &Path, max: u64) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let file = ssx_files::open_plain(path).ok()??;
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

fn keep(path: &Path, bytes: &[u8]) {
    if let Some(dir) = path.parent()
        && let Err(e) =
            ssx_files::create_dir_all(dir).and_then(|()| ssx_files::replace(path, bytes, &ssx_files::Options::new()))
    {
        ssx_core::eprintln!("news: {}: {e}", path.display());
    }
}

fn still_file(cache: &Path, url: &Url) -> PathBuf {
    let hash: [u8; 32] = Sha256::digest(url.as_str().as_bytes()).into();
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    cache.join(format!("still-{hex}"))
}

pub(super) fn read(place: &Place, send: &Sender<Loaded>) {
    let (feed_file, meta_file) = (place.cache.join("feed.json"), place.cache.join("feed.meta.json"));
    let kept = cached(&feed_file, feed::MAX_FEED_BYTES).and_then(|bytes| feed::parse(&bytes, &place.origin).ok());
    let agent = agent();
    if let Some(kept) = &kept {
        let _ = send.send(loaded(place, kept, None));
    }
    let meta: Meta = match kept {
        Some(_) => cached(&meta_file, MAX_META).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
        None => Meta::default(),
    };
    let answer = agent.as_ref().map_err(String::clone).and_then(|agent| ask(agent, &place.feed, &meta));
    let read = match answer {
        Ok(Answer::New { body, etag, modified }) => match feed::parse(&body, &place.origin) {
            Ok(read) => {
                keep(&feed_file, &body);
                let meta = Meta { etag, modified };
                keep(&meta_file, serde_json::to_string(&meta).unwrap_or_default().as_bytes());
                Some(read)
            }
            Err(e) => {
                ssx_core::eprintln!("news: {e}");
                kept
            }
        },
        Ok(Answer::Same) => kept,
        Ok(Answer::Gone) => {
            for file in [&feed_file, &meta_file] {
                let _ = std::fs::remove_file(file);
            }
            Some(feed::Read::default())
        }
        Err(e) => {
            ssx_core::eprintln!("news: {e}");
            kept
        }
    };
    let read = read.unwrap_or_default();
    let shown = loaded(place, &read, agent.as_ref().ok());
    prune(&place.cache, &read);
    let _ = send.send(shown);
}

fn loaded(place: &Place, read: &feed::Read, agent: Option<&ureq::Agent>) -> Loaded {
    let now = crate::updater::pc();
    let entries = feed::select(&read.entries, now, place.channel, 1 + super::RECENT);
    let mut news = News { page: read.page.clone(), ..News::default() };
    let mut mips = HashMap::new();
    for (n, entry) in entries.iter().enumerate() {
        let id = 1 + n as u64;
        let picture = entry.image.as_ref().and_then(|url| still(place, url, agent));
        if let Some(p) = picture
            && let (Ok(w), Ok(h)) = (u32::try_from(p.width), u32::try_from(p.height))
        {
            mips.insert(id, Mips::new(w, h, p.rgba));
        }
        let post = post(entry, entry.pinned_at(now));
        match n {
            0 => news.pinned = Some(post),
            _ => news.recent.push(post),
        }
    }
    (news, mips)
}

fn post(entry: &Entry, pinned: bool) -> Post {
    Post {
        kind: entry.kind.clone(),
        title: entry.title.clone(),
        summary: entry.summary.clone(),
        date: feed::day(entry.published),
        pinned,
        picture: None,
        link: entry.link.clone(),
    }
}

fn still(place: &Place, url: &Url, agent: Option<&ureq::Agent>) -> Option<Picture> {
    let file = still_file(&place.cache, url);
    if let Some(bytes) = cached(&file, MAX_IMAGE_BYTES) {
        match super::decode_still(&bytes, MAX_IMAGE_SIDE, url.as_str()) {
            Ok(p) => return Some(p),
            Err(e) => {
                ssx_core::eprintln!("news: {e}");
                let _ = std::fs::remove_file(&file);
            }
        }
    }
    let bytes = match fetch_still(agent?, url) {
        Ok(bytes) => bytes,
        Err(e) => {
            ssx_core::eprintln!("news: {e}");
            return None;
        }
    };
    match super::decode_still(&bytes, MAX_IMAGE_SIDE, url.as_str()) {
        Ok(p) => {
            keep(&file, &bytes);
            Some(p)
        }
        Err(e) => {
            ssx_core::eprintln!("news: {e}");
            None
        }
    }
}

fn prune(cache: &Path, read: &feed::Read) {
    let named: Vec<PathBuf> =
        read.entries.iter().filter_map(|e| e.image.as_ref()).map(|u| still_file(cache, u)).collect();
    let Ok(dir) = std::fs::read_dir(cache) else { return };
    for item in dir.flatten() {
        let path = item.path();
        let still = item.file_name().to_str().is_some_and(|n| n.starts_with("still-"));
        if still && !named.contains(&path) {
            let _ = std::fs::remove_file(&path);
        }
    }
}
