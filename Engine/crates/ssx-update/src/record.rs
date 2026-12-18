use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use ssx_files::newer::{Newer, Syntax};

use crate::disk::{Files, bytes, named};
use crate::json::{self, Members, Object, Refused, Value};
use crate::pointer::build_number;
use crate::types::{BuildId, Channel, Hash, Platform, Time, Version};

pub const FORMAT: u64 = 1;
pub const PRODUCT: &str = "project-avalanche";
pub const PORTABLE: &str = "portable";
pub const SETUP: &str = "setup";
const MAX_RECORD: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored<T> {
    Nothing,
    Damaged(String),
    Here(T),
}

impl<T> Stored<T> {
    pub fn here(self) -> Option<T> {
        match self {
            Self::Here(value) => Some(value),
            Self::Nothing | Self::Damaged(_) => None,
        }
    }

    fn map<U>(self, to: impl FnOnce(T) -> Result<U, Refused>) -> Stored<U> {
        match self {
            Self::Here(value) => to(value).map_or_else(|refused| Stored::Damaged(refused.to_string()), Stored::Here),
            Self::Nothing => Stored::Nothing,
            Self::Damaged(why) => Stored::Damaged(why),
        }
    }
}

pub(crate) fn load(path: &Path, limit: u64) -> io::Result<Stored<Object>> {
    let Some(bytes) = (match bytes(path, limit) {
        Err(e) if matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput) => {
            return Ok(Stored::Damaged(e.to_string()));
        }
        read => read?,
    }) else {
        return Ok(Stored::Nothing);
    };
    read(&bytes).map_err(|newer| named(path, io::Error::new(io::ErrorKind::Unsupported, newer.to_string())))
}

fn read(bytes: &[u8]) -> Result<Stored<Object>, Newer> {
    Syntax::Json.check(bytes, FORMAT as i64)?;
    let one = |object: &Object| object.get("format") == Some(&Value::Number(FORMAT));
    Ok(match json::read(bytes) {
        Ok(object) if one(&object) => Stored::Here(object),
        Ok(_) => Stored::Damaged("no format".into()),
        Err(refused) => Stored::Damaged(refused.to_string()),
    })
}

fn empty() -> Object {
    Object::from([("format".to_owned(), Value::Number(FORMAT))])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    object: Object,
}

impl Default for State {
    fn default() -> Self {
        Self { object: empty() }
    }
}

impl State {
    pub fn read(bytes: &[u8]) -> Result<Stored<Self>, Newer> {
        Ok(read(bytes)?.map(|object| Ok(Self { object })))
    }

    pub fn load(path: &Path) -> io::Result<Stored<Self>> {
        Ok(load(path, MAX_RECORD)?.map(|object| Ok(Self { object })))
    }

    pub fn bytes(&self) -> Vec<u8> {
        json::write(&self.object)
    }

    pub fn save(&self, files: &dyn Files, path: &Path) -> io::Result<()> {
        files.write(path, &self.bytes())
    }

    fn text(&self, name: &str) -> Option<&str> {
        Members::root(&self.object).may(name)?.text().ok()
    }

    fn set(&mut self, name: &str, value: Option<Value>) {
        match value {
            Some(value) => drop(self.object.insert(name.to_owned(), value)),
            None => drop(self.object.remove(name)),
        }
    }

    pub fn channel(&self, of: &str) -> Option<Channel> {
        self.text("channel").filter(|_| self.text("of") == Some(of)).and_then(Channel::parse)
    }

    pub fn whose(&self) -> Option<(Channel, &str)> {
        Some((Channel::parse(self.text("channel")?)?, self.text("of")?))
    }

    pub fn set_channel(&mut self, channel: Option<(Channel, &str)>) {
        self.set("channel", channel.map(|(channel, _)| channel.name().into()));
        self.set("of", channel.map(|(_, of)| of.into()));
    }

    pub fn keys(&self) -> Option<&[u8]> {
        self.text("keys").map(str::as_bytes)
    }

    pub fn set_keys(&mut self, file: &[u8]) {
        self.set("keys", std::str::from_utf8(file).ok().map(Value::from));
    }

    pub fn pointer(&self, channel: Channel) -> Option<&[u8]> {
        let pointers = Members::root(&self.object).may("pointers")?.object().ok()?;
        pointers.may(channel.name())?.text().ok().map(str::as_bytes)
    }

    pub fn set_pointer(&mut self, channel: Channel, file: &[u8]) {
        let mut pointers = match self.object.remove("pointers") {
            Some(Value::Object(pointers)) => pointers,
            _ => Object::new(),
        };
        if let Ok(text) = std::str::from_utf8(file) {
            pointers.insert(channel.name().to_owned(), text.into());
        }
        self.set("pointers", Some(Value::Object(pointers)));
    }
}

pub fn of(list: Option<&Hash>, id: &BuildId) -> String {
    list.map_or_else(|| format!("{}+{}", id.version, id.build), Hash::to_string)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    object: Object,
}

impl Install {
    pub fn read(bytes: &[u8]) -> Result<Stored<Self>, Newer> {
        Ok(read(bytes)?.map(|object| Ok(Self { object })))
    }

    pub fn new(platform: Platform, how: &str) -> Self {
        let mut object = empty();
        object.insert("product".into(), PRODUCT.into());
        object.insert("platform".into(), platform.name().into());
        object.insert("how".into(), how.into());
        Self { object }
    }

    pub fn load(path: &Path) -> io::Result<Stored<Self>> {
        Ok(load(path, MAX_RECORD)?.map(|object| Ok(Self { object })))
    }

    pub fn bytes(&self) -> Vec<u8> {
        json::write(&self.object)
    }

    pub fn save(&self, files: &dyn Files, path: &Path) -> io::Result<()> {
        files.write(path, &self.bytes())
    }

    pub fn is_ours(&self) -> bool {
        Members::root(&self.object).may("product").and_then(|product| product.text().ok()) == Some(PRODUCT)
    }

    pub fn how(&self) -> Option<&str> {
        Members::root(&self.object).may("how")?.text().ok()
    }

    pub fn set_how(&mut self, how: &str) {
        self.object.insert("how".into(), how.into());
    }

    pub fn platform(&self) -> Option<Platform> {
        Members::root(&self.object).may("platform")?.parsed(Platform::parse, "").ok()
    }

    pub fn part(&self, id: &str) -> Option<bool> {
        Members::root(&self.object).may("parts")?.object().ok()?.may(id)?.flag().ok()
    }

    pub fn set_parts(&mut self, parts: &BTreeMap<String, bool>) {
        let mut said = match self.object.remove("parts") {
            Some(Value::Object(said)) => said,
            _ => Object::new(),
        };
        said.extend(parts.iter().map(|(id, wanted)| (id.clone(), Value::Flag(*wanted))));
        self.object.insert("parts".into(), Value::Object(said));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: BuildId,
    pub list: Hash,
    pub channel: Option<Channel>,
    pub replaced_by: Hash,
    pub made: Time,
}

impl Kept {
    pub fn read(bytes: &[u8]) -> Result<Stored<Self>, Newer> {
        Ok(read(bytes)?.map(|object| Self::of(&object)))
    }

    pub fn load(path: &Path) -> io::Result<Stored<Self>> {
        Ok(load(path, MAX_RECORD)?.map(|object| Self::of(&object)))
    }

    fn of(object: &Object) -> Result<Self, Refused> {
        let root = Members::root(object);
        Ok(Self {
            id: BuildId {
                version: root.get("version")?.parsed(Version::parse, "a version")?,
                build: build_number(&root.get("build")?)?,
            },
            list: root.get("list")?.hash()?,
            channel: root.may("channel").map(|c| c.parsed(Channel::parse, "a channel")).transpose()?,
            replaced_by: root.get("replaced_by")?.hash()?,
            made: root.get("made")?.time()?,
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut object = empty();
        let mut set = |name: &str, value: Value| drop(object.insert(name.to_owned(), value));
        set("version", self.id.version.to_string().into());
        set("build", Value::Number(self.id.build.into()));
        set("list", self.list.to_string().into());
        if let Some(channel) = self.channel {
            set("channel", channel.name().into());
        }
        set("replaced_by", self.replaced_by.to_string().into());
        set("made", self.made.to_string().into());
        json::write(&object)
    }
}
