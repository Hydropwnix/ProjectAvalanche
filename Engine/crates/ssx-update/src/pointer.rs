use url::Url;

use crate::json::{self, Field, LARGEST, Members, Refused};
use crate::keys::{head, life};
use crate::list::MAX_LIST;
use crate::types::{BuildId, Channel, Hash, Platform, Time, Version};

pub const MAX_POINTER: usize = 64 * 1024;
const MAX_DAYS: i64 = 370;
const MAX_WITHDRAWN: usize = 1000;
const MAX_BASES: usize = 8;
const MAX_LABEL: usize = 100;
const MAX_NOTES: usize = 8 * 1024;
const MAX_URL: usize = 2048;
const MAX_SETUP: u64 = 1 << 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pair {
    pub epoch: u64,
    pub counter: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub sha256: Hash,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pointer {
    pub platform: Platform,
    pub channel: Channel,
    pub pair: Pair,
    pub created: Time,
    pub expires: Time,
    pub id: BuildId,
    pub label: String,
    pub list: Hash,
    pub list_size: u64,
    pub withdrawn: Vec<u16>,
    pub bases: Vec<Base>,
    pub notes: Option<String>,
    pub page: Option<Url>,
    pub setup: Option<Setup>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Addresses {
    #[default]
    Https,
    #[cfg(any(test, feature = "testkit"))]
    HttpsOrThisPc,
}

impl Addresses {
    pub fn allow(self, url: &Url) -> bool {
        let scheme = match self {
            Self::Https => url.scheme() == "https",
            #[cfg(any(test, feature = "testkit"))]
            Self::HttpsOrThisPc => {
                url.scheme() == "https" || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
            }
        };
        scheme && url.has_host() && url.username().is_empty() && url.password().is_none()
    }
}

impl Base {
    pub fn parse(text: &str, addresses: Addresses) -> Option<Self> {
        let plain = text.len() <= MAX_URL && text.bytes().all(|b| b.is_ascii_graphic()) && text.ends_with('/');
        if !plain || text.matches("{build}").count() != 1 || text.contains(['?', '#', '\\']) {
            return None;
        }
        let at = |n: &str| Url::parse(&text.replace("{build}", n)).ok().filter(|url| addresses.allow(url));
        let (one, two) = (at("1")?, at("2")?);
        (one.path() != two.path() && one.origin() == two.origin()).then(|| Self(text.to_owned()))
    }

    pub fn object(&self, build: u16, object: &str) -> Option<Url> {
        Url::parse(&format!("{}{object}", self.0.replace("{build}", &build.to_string()))).ok()
    }
}

impl Pointer {
    pub fn read(document: &[u8], addresses: Addresses) -> Result<Self, Refused> {
        let object = json::read(document)?;
        let root = Members::root(&object);
        head(&root, "pointer")?;
        let (created, expires) = life(&root, MAX_DAYS)?;
        let list = root.get("list")?.object()?;
        let version = root.get("version")?.parsed(Version::parse, "a version (0.5.0, 0.5.0-dev)")?;
        let id = BuildId { version, build: build_number(&root.get("build")?)? };
        let withdrawn: Vec<u16> = match root.may("withdrawn") {
            Some(named) => named.list(MAX_WITHDRAWN)?.iter().map(build_number).collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        if withdrawn.contains(&id.build) {
            return Err(root.refused("withdrawn", "the build the pointer names"));
        }
        let bases = root.get("bases")?;
        let patterns = bases.list(MAX_BASES)?;
        if patterns.is_empty() {
            return Err(bases.refused("no address"));
        }
        let base = |field: &Field<'_>| {
            field.parsed(|t| Base::parse(t, addresses), "an https address with one {build} in its path, ending with /")
        };
        let label = match root.may("label") {
            Some(label) => text(&label, |t| t.chars().count() <= MAX_LABEL)?,
            None => version.to_string(),
        };
        let platform = root.get("platform")?.parsed(Platform::parse, "a platform")?;
        let setup = match root.may("setup") {
            Some(named) if platform != Platform::WindowsX64 => return Err(named.refused("Setup is Windows' alone")),
            Some(named) => {
                let setup = named.object()?;
                let size = setup.get("size")?;
                let bytes = size.number(MAX_SETUP)?;
                if bytes == 0 {
                    return Err(size.refused("no bytes"));
                }
                Some(Setup { sha256: setup.get("sha256")?.hash()?, size: bytes })
            }
            None => None,
        };
        Ok(Self {
            platform,
            channel: root.get("channel")?.parsed(Channel::parse, "a channel")?,
            pair: Pair { epoch: root.get("epoch")?.number(LARGEST)?, counter: root.get("counter")?.number(LARGEST)? },
            created,
            expires,
            id,
            label,
            list: list.get("sha256")?.hash()?,
            list_size: list.get("size")?.number(MAX_LIST as u64)?,
            withdrawn,
            bases: patterns.iter().map(base).collect::<Result<_, _>>()?,
            notes: root.may("notes").map(|n| text(&n, |t| t.len() <= MAX_NOTES)).transpose()?,
            page: root.may("page").map(|p| p.parsed(|t| page(t, addresses), "an https address")).transpose()?,
            setup,
        })
    }
}

pub(crate) fn build_number(field: &Field<'_>) -> Result<u16, Refused> {
    let number = field.number(u16::MAX.into())?;
    u16::try_from(number).map_err(|_| field.refused("more than 65535"))
}

fn text(field: &Field<'_>, short: impl Fn(&str) -> bool) -> Result<String, Refused> {
    let text = field.text()?;
    short(text).then(|| text.to_owned()).ok_or_else(|| field.refused("too long"))
}

fn page(text: &str, addresses: Addresses) -> Option<Url> {
    Url::parse(text).ok().filter(|url| text.len() <= MAX_URL && addresses.allow(url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Value;
    use crate::testkit::docs;

    fn changed(change: impl FnOnce(&mut json::Object)) -> Result<Pointer, Refused> {
        let mut object = docs::pointer(&docs::PointerOf::default());
        change(&mut object);
        Pointer::read(&json::write(&object), Addresses::Https)
    }

    #[test]
    fn a_pointer_names_a_build() {
        let pointer = changed(|_| ()).unwrap();
        assert_eq!((pointer.label.as_str(), pointer.withdrawn.len()), ("0.5.0", 0));
        for name in
            ["platform", "channel", "epoch", "counter", "created", "expires", "version", "build", "list", "bases"]
        {
            assert_eq!(changed(|o| drop(o.remove(name))).unwrap_err(), Refused::new(name, "missing"));
        }
        for (days, good) in [(370, true), (371, false), (-1, false)] {
            let read = changed(|o| {
                let created = Time::parse(match &o["created"] {
                    Value::Text(t) => t,
                    _ => unreachable!("a text"),
                });
                o.insert("expires".into(), created.unwrap().plus_days(days).to_string().into());
            });
            assert_eq!(read.is_ok(), good, "{days}");
        }
        for (name, value) in [
            ("platform", Value::from("macos")),
            ("channel", "beta".into()),
            ("build", Value::Number(65_536)),
            ("withdrawn", Value::List(vec![Value::Number(217)])),
            ("withdrawn", Value::List(vec![Value::Number(1); 1001])),
            ("label", "x".repeat(101).into()),
            ("notes", "x".repeat(8193).into()),
            ("page", "http://example.org/".into()),
            ("page", "https://user@example.org/".into()),
            ("page", "javascript:alert(1)".into()),
            ("version", "0.5".into()),
            ("bases", Value::List(Vec::new())),
            ("bases", Value::List(vec!["https://example.org/{build}/".into(); 9])),
        ] {
            let shown = format!("{value:.80?}");
            assert!(
                changed(|o| drop(o.insert(name.into(), value))).unwrap_err().at.starts_with(name),
                "{name} {shown}"
            );
        }
        assert!(changed(|o| drop(o.insert("label".into(), "ä".repeat(100).into()))).is_ok(), "characters, not bytes");
    }

    #[test]
    fn setup_is_named_in_a_pointer_for_windows_alone() {
        let named = |sha256: &str, size: u64| {
            Value::Object(json::Object::from([("sha256".into(), sha256.into()), ("size".into(), Value::Number(size))]))
        };
        let hash = Hash::of(b"Setup").to_string();
        let windows = |o: &mut json::Object| drop(o.insert("platform".into(), "windows-x64".into()));
        assert_eq!(changed(windows).unwrap().setup, None);
        let read = changed(|o| {
            windows(o);
            o.insert("setup".into(), named(&hash, 97_194_600));
        });
        assert_eq!(read.unwrap().setup, Some(Setup { sha256: Hash::of(b"Setup"), size: 97_194_600 }));
        for (value, on_windows) in [
            (named(&hash, 0), true),
            (named(&hash, (1 << 32) + 1), true),
            (named("sha256:00", 1), true),
            (Value::from("sha256:00"), true),
            (Value::Object(json::Object::from([("size".into(), Value::Number(1))])), true),
            (named(&hash, 97_194_600), false),
        ] {
            let read = changed(|o| {
                if on_windows {
                    windows(o);
                }
                o.insert("setup".into(), value.clone());
            });
            assert!(read.unwrap_err().at.starts_with("setup"), "{value:?} {on_windows}");
        }
    }

    #[test]
    fn bases_are_patterns_of_one_address() {
        let base = Base::parse("https://example.org/download/build-{build}/", Addresses::Https).unwrap();
        assert_eq!(base.object(217, "ab.zst").unwrap().as_str(), "https://example.org/download/build-217/ab.zst");
        for bad in [
            "http://example.org/{build}/",
            "https://example.org/{build}",
            "https://example.org/",
            "https://example.org/{build}/{build}/",
            "https://{build}.example.org/",
            "https://example.org:{build}/",
            "https://example.org/a?b={build}/",
            "https://example.org/#{build}/",
            "https://user:word@example.org/{build}/",
            "https://example.org/..\\{build}/",
            "https:///{build}/",
            "file:///{build}/",
            " https://example.org/{build}/",
            "https://example.org/ä/{build}/",
            "/{build}/",
        ] {
            assert_eq!(Base::parse(bad, Addresses::Https), None, "{bad}");
        }
        let here = "http://127.0.0.1:8080/{build}/";
        assert!(Base::parse(here, Addresses::Https).is_none());
        assert!(Base::parse(here, Addresses::HttpsOrThisPc).is_some());
        assert!(Base::parse("http://127.0.0.2/{build}/", Addresses::HttpsOrThisPc).is_none());
    }
}
