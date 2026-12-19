use ssx_update::types::Time;
use url::Url;

// PORT(choice): the website's production host (Project-Avalanche-Website: `Dockerfile` and `docker-compose.yaml`,
// `SITE_URL=https://projavalanche.com`, the host the mod index is served from, `ssx_core::MODS_INDEX_URL`) and the
// feed's path the approved design names (`/news/feed.json`); the website has no feed yet, and its 404 is the
// launcher's "no news". The console had no launcher.
pub const FEED_URL: &str = "https://projavalanche.com/news/feed.json";
pub const NEWS_PAGE: &str = "https://projavalanche.com/news/";

// PORT(choice): the feed's limits of the approved design (a 1 MB cap, at most 50 items read; a summary of at most 160
// characters, the website's front matter), and the launcher's own for the rest: a title of 120 characters (the card
// shows two lines), an id of 256, a picture's description of 200, an address of 2048 characters. The console had no
// launcher.
pub const MAX_FEED_BYTES: u64 = 1_000_000;
pub const MAX_ITEMS: usize = 50;
const MAX_ID: usize = 256;
const MAX_TITLE: usize = 120;
const MAX_SUMMARY: usize = 160;
const MAX_ALT: usize = 200;
const MAX_URL: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Origin {
    pub fn of(url: &Url) -> Option<Self> {
        Some(Self {
            scheme: url.scheme().to_owned(),
            host: url.host_str()?.to_owned(),
            port: url.port_or_known_default(),
        })
    }

    pub fn holds(&self, url: &Url) -> bool {
        url.scheme() == self.scheme
            && url.host_str() == Some(self.host.as_str())
            && url.port_or_known_default() == self.port
            && url.username().is_empty()
            && url.password().is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedChannel {
    Release,
    Candidate,
    Dev,
}

impl FeedChannel {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "release" => Some(Self::Release),
            "candidate" => Some(Self::Candidate),
            "dev" => Some(Self::Dev),
            _ => None,
        }
    }

    pub fn of_version(version: &str) -> Self {
        match crate::ui::play_state::channel_of(version) {
            "Dev" => Self::Dev,
            "Release candidate" => Self::Candidate,
            _ => Self::Release,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub published: Time,
    pub link: Option<Link>,
    pub image: Option<Url>,
    pub image_alt: String,
    pub pinned_until: Option<Time>,
    pub order: Option<i64>,
    pub expires: Option<Time>,
    pub channels: Option<Vec<FeedChannel>>,
}

impl Entry {
    pub fn pinned_at(&self, now: Time) -> bool {
        self.pinned_until.is_some_and(|until| now < until)
    }

    fn shown_in(&self, now: Time, channel: FeedChannel) -> bool {
        self.expires.is_none_or(|end| now < end) && self.channels.as_ref().is_none_or(|c| c.contains(&channel))
    }
}

pub fn plain(text: &str, max: usize) -> String {
    let kept: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !ssx_core::text::is_hidden(*c))
        .collect();
    kept.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

pub fn rfc3339(text: &str) -> Option<Time> {
    let b = text.as_bytes();
    if b.len() < 20 || !text.is_ascii() {
        return None;
    }
    let base = Time::parse(&format!("{}Z", text.get(..19)?.replacen('t', "T", 1)))?;
    let mut rest = text.get(19..)?;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        rest = fraction.get(digits..)?;
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let (sign, hm) = match rest.as_bytes().first() {
                Some(b'+') => (1, rest.get(1..)?),
                Some(b'-') => (-1, rest.get(1..)?),
                _ => return None,
            };
            let (h, m) = hm.split_once(':')?;
            let two =
                |s: &str| (s.len() == 2 && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse::<i64>().ok())?;
            let (h, m) = (two(h)?, two(m)?);
            if h > 23 || m > 59 {
                return None;
            }
            sign * (h * 3600 + m * 60)
        }
    };
    Some(Time(base.0 - offset))
}

pub fn day(time: Time) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let day = time.day();
    let mut parts = day.split('-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else { return day };
    let month = m.parse::<usize>().ok().and_then(|m| MONTHS.get(m.wrapping_sub(1)));
    match (month, d.parse::<u32>()) {
        (Some(month), Ok(d)) => format!("{d} {month} {y}"),
        _ => day,
    }
}

#[derive(serde::Deserialize)]
struct Feed {
    version: String,
    items: Vec<serde_json::Value>,
    #[serde(default)]
    home_page_url: Option<String>,
}

#[derive(serde::Deserialize)]
struct Item {
    id: serde_json::Value,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    date_published: Option<String>,
    #[serde(default, rename = "_launcher")]
    launcher: Option<Launcher>,
}

#[derive(Default, serde::Deserialize)]
struct Launcher {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    pin: bool,
    #[serde(default)]
    pin_until: Option<String>,
    #[serde(default)]
    order: Option<i64>,
    #[serde(default)]
    expires: Option<String>,
    #[serde(default)]
    channels: Option<Vec<String>>,
    #[serde(default)]
    image_alt: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub entries: Vec<Entry>,
    pub page: Option<String>,
}

pub fn parse(bytes: &[u8], origin: &Origin) -> Result<Read, String> {
    if bytes.len() as u64 > MAX_FEED_BYTES {
        return Err(format!("the feed is {} bytes, more than {MAX_FEED_BYTES}", bytes.len()));
    }
    let feed: Feed = serde_json::from_slice(bytes).map_err(|e| format!("the feed is no JSON Feed: {e}"))?;
    if !feed.version.starts_with("https://jsonfeed.org/version/1") {
        return Err(format!("the feed says version {}", ssx_core::text::shown(&feed.version)));
    }
    let page = feed.home_page_url.as_deref().and_then(address).filter(|u| origin.holds(u)).map(String::from);
    let entries = feed.items.into_iter().take(MAX_ITEMS).filter_map(|item| entry(item, origin)).collect();
    Ok(Read { entries, page })
}

fn address(text: &str) -> Option<Url> {
    (text.len() <= MAX_URL).then(|| Url::parse(text).ok())?
}

fn entry(value: serde_json::Value, origin: &Origin) -> Option<Entry> {
    let item: Item = serde_json::from_value(value).ok()?;
    let id = match &item.id {
        serde_json::Value::String(s) => plain(s, MAX_ID),
        serde_json::Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let title = plain(item.title.as_deref()?, MAX_TITLE);
    if id.is_empty() || title.is_empty() {
        return None;
    }
    let published = rfc3339(item.date_published.as_deref()?)?;
    let l = item.launcher.unwrap_or_default();
    let pinned_until = l.pin_until.as_deref().filter(|_| l.pin).and_then(rfc3339);
    let expires = match l.expires.as_deref() {
        Some(text) => Some(rfc3339(text)?),
        None => None,
    };
    let channels = l.channels.map(|names| names.iter().filter_map(|n| FeedChannel::parse(n)).collect());
    let link = item.url.as_deref().and_then(address).filter(|u| u.scheme() == "https" || origin.holds(u));
    let link = link.map(|u| Link { own: origin.holds(&u), url: u.to_string() });
    let image = item.image.as_deref().and_then(address).filter(|u| origin.holds(u));
    Some(Entry {
        id,
        kind: kind(l.kind.as_deref()).to_owned(),
        title,
        summary: item.summary.as_deref().map(|s| plain(s, MAX_SUMMARY)).unwrap_or_default(),
        published,
        link,
        image,
        image_alt: l.image_alt.as_deref().map(|s| plain(s, MAX_ALT)).unwrap_or_default(),
        pinned_until,
        order: l.order,
        expires,
        channels,
    })
}

// PORT(choice): the approved design's four kinds (patch, community, mods, event) as its mockup labels them (PATCH
// NOTES, COMMUNITY, MODS, EVENT); a kind the launcher does not know is labelled NEWS, so a later kind does not hide a
// post. The console had no launcher.
fn kind(kind: Option<&str>) -> &'static str {
    match kind {
        Some("patch") => "Patch notes",
        Some("community") => "Community",
        Some("mods") => "Mods",
        Some("event") => "Event",
        _ => "News",
    }
}

pub fn select(entries: &[Entry], now: Time, channel: FeedChannel, most: usize) -> Vec<Entry> {
    let mut shown: Vec<&Entry> = entries.iter().filter(|e| e.shown_in(now, channel)).collect();
    shown.sort_by(|a, b| {
        let key = |e: &Entry| (!e.pinned_at(now), if e.pinned_at(now) { e.order.unwrap_or(i64::MAX) } else { 0 });
        key(a).cmp(&key(b)).then(b.published.cmp(&a.published))
    });
    shown.into_iter().take(most).cloned().collect()
}
