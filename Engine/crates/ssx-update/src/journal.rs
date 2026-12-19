use std::collections::BTreeSet;

use crate::json::{self, Field, Members, Object, Refused, Value};
use crate::path::FilePath;
use crate::pointer::build_number;
use crate::record::FORMAT;
use crate::types::{BuildId, Channel, Hash, Platform, Version};

pub const MAX_JOURNAL: u64 = 4 << 20;
const MAX_FILES: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Build(u16),
    Repair,
    Unlisted,
}

impl Keep {
    pub fn name(self) -> String {
        match self {
            Self::Build(number) => number.to_string(),
            Self::Repair => "repair".into(),
            Self::Unlisted => "unlisted".into(),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "repair" => Some(Self::Repair),
            "unlisted" => Some(Self::Unlisted),
            number => ssx_core::build::parse_number(number).map(Self::Build),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Before {
    pub list: Option<Hash>,
    pub channel: Option<Channel>,
    pub of: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct After {
    pub list: Hash,
    pub channel: Option<Channel>,
    pub id: BuildId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launcher {
    pub old: Hash,
    pub new: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moves {
    pub path: FilePath,
    pub hash: Hash,
    pub program: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub platform: Platform,
    pub keep: Keep,
    pub before: Before,
    pub after: After,
    pub launcher: Option<Launcher>,
    pub leaves: Vec<Moves>,
    pub comes: Vec<Moves>,
    pub done: bool,
}

impl Change {
    pub fn read(bytes: &[u8]) -> Result<Self, Refused> {
        let object = json::read(bytes)?;
        let root = Members::root(&object);
        if root.get("format")?.number(FORMAT)? != FORMAT {
            return Err(root.refused("format", "not 1"));
        }
        let platform = root.get("platform")?.parsed(Platform::parse, "a platform")?;
        let channel = |of: &Members<'_>| of.may("channel").map(|c| c.parsed(Channel::parse, "a channel")).transpose();
        let (old, new) = (root.get("old")?.object()?, root.get("new")?.object()?);
        let whose = |t: &str| (t.len() <= 64).then(|| t.to_owned());
        let before = Before {
            list: old.may("list").map(|l| l.hash()).transpose()?,
            channel: channel(&old)?,
            of: old.may("of").map(|o| o.parsed(whose, "a hash or a build")).transpose()?,
        };
        let id = BuildId {
            version: new.get("version")?.parsed(Version::parse, "a version")?,
            build: build_number(&new.get("build")?)?,
        };
        let launcher = |field: Field<'_>| -> Result<Launcher, Refused> {
            let both = field.object()?;
            let launcher = Launcher { old: both.get("old")?.hash()?, new: both.get("new")?.hash()? };
            (launcher.old != launcher.new).then_some(launcher).ok_or_else(|| field.refused("the same twice"))
        };
        Ok(Self {
            platform,
            keep: root.get("kept")?.parsed(Keep::parse, "a build number, repair or unlisted")?,
            before,
            after: After { list: new.get("list")?.hash()?, channel: channel(&new)?, id },
            launcher: root.may("launcher").map(launcher).transpose()?,
            leaves: moves(&root.get("leaves")?, platform, true)?,
            comes: moves(&root.get("comes")?, platform, false)?,
            done: root.may("done").map(|d| d.flag()).transpose()?.unwrap_or(false),
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        let object = |members: Vec<(&str, Option<Value>)>| -> Object {
            members.into_iter().filter_map(|(name, value)| Some((name.to_owned(), value?))).collect()
        };
        let hash = |hash: &Hash| Some(Value::from(hash.to_string()));
        let channel = |channel: Option<Channel>| channel.map(|c| c.name().into());
        let moves = |files: &[Moves]| {
            let file = |m: &Moves| {
                let program = m.program.then_some(Value::Flag(true));
                object(vec![("path", Some(m.path.as_str().into())), ("sha256", hash(&m.hash)), ("program", program)])
            };
            Some(Value::List(files.iter().map(|m| Value::Object(file(m))).collect()))
        };
        let Before { list, channel: was, of } = &self.before;
        let old = object(vec![
            ("list", list.as_ref().and_then(hash)),
            ("channel", channel(*was)),
            ("of", of.clone().map(Value::from)),
        ]);
        let After { list, channel: becomes, id } = &self.after;
        let new = object(vec![
            ("list", hash(list)),
            ("channel", channel(*becomes)),
            ("version", Some(id.version.to_string().into())),
            ("build", Some(Value::Number(id.build.into()))),
        ]);
        let launcher = self.launcher.map(|l| Value::Object(object(vec![("old", hash(&l.old)), ("new", hash(&l.new))])));
        json::write(&object(vec![
            ("format", Some(Value::Number(FORMAT))),
            ("platform", Some(self.platform.name().into())),
            ("kept", Some(self.keep.name().into())),
            ("old", Some(Value::Object(old))),
            ("new", Some(Value::Object(new))),
            ("launcher", launcher),
            ("leaves", moves(&self.leaves)),
            ("comes", moves(&self.comes)),
            ("done", self.done.then_some(Value::Flag(true))),
        ]))
    }
}

fn moves(field: &Field<'_>, platform: Platform, leaves: bool) -> Result<Vec<Moves>, Refused> {
    let mut seen = BTreeSet::new();
    let mut moves = Vec::new();
    for entry in field.list(MAX_FILES)? {
        let file = entry.object()?;
        let place = file.get("path")?;
        let text = place.text()?;
        let path = match FilePath::parse_flat(text, platform).filter(|_| leaves) {
            Some(flat) => flat,
            None => FilePath::parse(text, platform).map_err(|why| place.refused(why))?,
        };
        if path.as_str() == platform.launcher() || !seen.insert(path.key()) {
            return Err(place.refused("the launcher, or named twice"));
        }
        let program = file.may("program").map(|p| p.flag()).transpose()?.unwrap_or(false);
        moves.push(Moves { path, hash: file.get("sha256")?.hash()?, program });
    }
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change() -> Change {
        let platform = Platform::LinuxX64;
        let moved = |path: &str, program| Moves {
            path: FilePath::parse(path, platform).unwrap(),
            hash: Hash::of(path.as_bytes()),
            program,
        };
        Change {
            platform,
            keep: Keep::Build(216),
            before: Before { list: Some(Hash::of(b"1")), channel: Some(Channel::Release), of: Some("x".into()) },
            after: After {
                list: Hash::of(b"2"),
                channel: Some(Channel::Dev),
                id: BuildId { version: Version::parse("0.5.1-dev").unwrap(), build: 230 },
            },
            launcher: Some(Launcher { old: Hash::of(b"3"), new: Hash::of(b"4") }),
            leaves: vec![moved("app/a", false)],
            comes: vec![moved("app/a", true), moved("app/b/c", false)],
            done: false,
        }
    }

    #[test]
    fn a_change_is_read_as_it_was_written() {
        let mut change = change();
        assert_eq!(Change::read(&change.bytes()).as_ref(), Ok(&change));
        change.leaves.extend(FilePath::parse_flat("README.txt", change.platform).map(|path| Moves {
            path,
            hash: Hash::of(b""),
            program: false,
        }));
        (change.keep, change.launcher, change.done) = (Keep::Unlisted, None, true);
        change.before = Before::default();
        assert_eq!(Change::read(&change.bytes()).as_ref(), Ok(&change));
    }

    #[test]
    fn a_damaged_journal_is_none() {
        let good = change().bytes();
        for end in 0..good.len() - 1 {
            assert!(Change::read(&good[..end]).is_err(), "cut at {end}");
        }
        let text = String::from_utf8(good).unwrap();
        for (from, to) in [
            ("\"app/b/c\"", "\"../b/c\""),
            ("\"app/b/c\"", "\"project-avalanche\""),
            ("\"app/b/c\"", "\"README.txt\""),
            ("\"app/b/c\"", "\"app/A\""),
            ("\"216\"", "\"../216\""),
            ("\"216\"", "\"0216\""),
            ("linux-x64", "linux-arm"),
            ("\"format\": 1", "\"format\": 2"),
        ] {
            assert!(text.contains(from), "{from}");
            assert!(Change::read(text.replace(from, to).as_bytes()).is_err(), "{from} -> {to}");
        }
    }
}
