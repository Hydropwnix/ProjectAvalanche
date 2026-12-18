use super::{Key, NOW};
use crate::json::{Object, Value};
use crate::types::{Channel, Hash, Line, Platform, Time, Version};

fn object<const N: usize>(members: [(&str, Value); N]) -> Object {
    members.into_iter().map(|(name, value)| (name.to_owned(), value)).collect()
}

fn document<const N: usize>(kind: &str, members: [(&str, Value); N]) -> Object {
    let mut object = object(members);
    object.insert("format".into(), Value::Number(1));
    object.insert("type".into(), kind.into());
    object.insert("product".into(), "project-avalanche".into());
    object
}

pub fn keys(counter: u64, created: Time, channels: &[(Channel, u64, &[&Key])]) -> Object {
    let channel = |epoch: u64, keys: &[&Key]| {
        let keys = keys.iter().map(|key| key.public_text().into()).collect();
        Value::Object(object([("epoch", epoch.into()), ("keys", Value::List(keys))]))
    };
    let channels = channels.iter().map(|&(name, epoch, keys)| (name.name().to_owned(), channel(epoch, keys))).collect();
    document(
        "keys",
        [
            ("counter", counter.into()),
            ("created", created.to_string().into()),
            ("expires", created.plus_days(430).to_string().into()),
            ("channels", Value::Object(channels)),
        ],
    )
}

#[derive(Clone, Debug)]
pub struct PointerOf {
    pub platform: Platform,
    pub channel: Channel,
    pub epoch: u64,
    pub counter: u64,
    pub created: Time,
    pub days: i64,
    pub version: String,
    pub build: u16,
    pub list: Vec<u8>,
    pub withdrawn: Vec<u16>,
    pub bases: Vec<String>,
    pub setup: Option<crate::pointer::Setup>,
}

impl Default for PointerOf {
    fn default() -> Self {
        Self {
            platform: Platform::LinuxX64,
            channel: Channel::Release,
            epoch: 1,
            counter: 1,
            created: NOW,
            days: 180,
            version: "0.5.0".into(),
            build: 217,
            list: b"a list".to_vec(),
            withdrawn: Vec::new(),
            bases: vec!["https://example.org/build-{build}/".into()],
            setup: None,
        }
    }
}

pub fn pointer(of: &PointerOf) -> Object {
    let list =
        object([("sha256", Hash::of(&of.list).to_string().into()), ("size", Value::Number(of.list.len() as u64))]);
    let mut pointer = document(
        "pointer",
        [
            ("platform", of.platform.name().into()),
            ("channel", of.channel.name().into()),
            ("epoch", of.epoch.into()),
            ("counter", of.counter.into()),
            ("created", of.created.to_string().into()),
            ("expires", of.created.plus_days(of.days).to_string().into()),
            ("version", of.version.clone().into()),
            ("build", Value::Number(of.build.into())),
            ("list", Value::Object(list)),
            ("withdrawn", Value::List(of.withdrawn.iter().map(|n| Value::Number((*n).into())).collect())),
            ("bases", Value::List(of.bases.iter().map(|b| b.clone().into()).collect())),
        ],
    );
    if let Some(setup) = of.setup {
        let named = object([("sha256", setup.sha256.to_string().into()), ("size", Value::Number(setup.size))]);
        pointer.insert("setup".into(), Value::Object(named));
    }
    pointer
}

pub fn packed(bytes: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
}

pub fn file(path: &str, bytes: &[u8], part: &str) -> Object {
    let whole = packed(bytes);
    let whole = object([
        ("method", "zst".into()),
        ("sha256", Hash::of(&whole).to_string().into()),
        ("size", Value::Number(whole.len() as u64)),
    ]);
    object([
        ("path", path.into()),
        ("part", part.into()),
        ("size", Value::Number(bytes.len() as u64)),
        ("sha256", Hash::of(bytes).to_string().into()),
        ("whole", Value::Object(whole)),
    ])
}

pub fn list(version: &str, build: u16, platform: Platform, files: &[(&str, &[u8], &str)]) -> Object {
    let mut parts: Vec<&str> = files.iter().map(|(_, _, part)| *part).collect();
    parts.sort_unstable();
    parts.dedup();
    let part = |id: &&str| Value::Object(object([("id", (*id).into()), ("required", (*id == "core").into())]));
    let line = Version::parse(version).map_or(Line::Stable, |v| Line::of(&v));
    document(
        "build",
        [
            ("platform", platform.name().into()),
            ("line", line.name().into()),
            ("version", version.into()),
            ("build", Value::Number(build.into())),
            ("created", NOW.to_string().into()),
            ("parts", Value::List(parts.iter().map(part).collect())),
            ("files", Value::List(files.iter().map(|(p, b, part)| Value::Object(file(p, b, part))).collect())),
        ],
    )
}
