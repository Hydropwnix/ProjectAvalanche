use std::collections::{BTreeMap, BTreeSet};

use crate::json::{self, Field, Members, Refused};
use crate::keys::head;
use crate::path::FilePath;
use crate::pointer::build_number;
use crate::types::{BuildId, Hash, Line, Platform, Time, Version};

pub const MAX_LIST: usize = 8 * 1024 * 1024;
const MAX_FILES: usize = 2000;
const MAX_PATCHES: usize = 16;
const MAX_PARTS: usize = 16;
const MAX_PART_ID: usize = 32;
pub const MAX_FILE: u64 = 1 << 30;
pub const MAX_BUILD: u64 = 4 << 30;
const MAX_OVER: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Zst,
    Bsdiff,
}

impl Method {
    pub fn ending(self) -> &'static str {
        match self {
            Self::Zst => "zst",
            Self::Bsdiff => "bsdiff",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub method: Method,
    pub hash: Hash,
    pub size: u64,
}

impl Object {
    pub fn name(&self) -> String {
        format!("{}.{}", self.hash, self.method.ending())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub from: Hash,
    pub object: Object,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: FilePath,
    pub part: String,
    pub size: u64,
    pub hash: Hash,
    pub program: bool,
    pub check: bool,
    pub whole: Object,
    pub patches: Vec<Patch>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub required: bool,
    pub default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats {
    pub reads_from: u64,
    pub reads_to: u64,
    pub writes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Data {
    Profiles,
    Settings,
    Mods,
    GameData,
}

impl Data {
    pub const ALL: [Self; 4] = [Self::Profiles, Self::Settings, Self::Mods, Self::GameData];

    pub fn name(self) -> &'static str {
        match self {
            Self::Profiles => "profiles",
            Self::Settings => "settings",
            Self::Mods => "mods",
            Self::GameData => "game_data",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildList {
    pub platform: Platform,
    pub line: Line,
    pub id: BuildId,
    pub commit: Option<String>,
    pub created: Time,
    pub protocol: Option<u64>,
    pub data: BTreeMap<Data, Formats>,
    pub parts: Vec<Part>,
    pub files: Vec<File>,
}

impl BuildList {
    pub fn read(document: &[u8]) -> Result<Self, Refused> {
        let object = json::read(document)?;
        let root = Members::root(&object);
        head(&root, "build")?;
        let platform = root.get("platform")?.parsed(Platform::parse, "a platform")?;
        let version = root.get("version")?.parsed(Version::parse, "a version (0.5.0, 0.5.0-dev)")?;
        let line = root.get("line")?.parsed(Line::parse, "stable or dev")?;
        if line != Line::of(&version) {
            return Err(root.refused("line", "not the version's (dev is a version with -dev)"));
        }
        let commit = |t: &str| (t.len() == 40 && t.bytes().all(|b| b.is_ascii_hexdigit())).then(|| t.to_owned());
        let parts = parts(&root.get("parts")?)?;
        let files = root.get("files")?;
        let files = files.list(MAX_FILES)?.iter().map(|f| file(f, platform, &parts)).collect::<Result<Vec<_>, _>>()?;
        whole(&files, platform, &parts).map_err(|why| root.refused("files", why))?;
        Ok(Self {
            platform,
            line,
            id: BuildId { version, build: build_number(&root.get("build")?)? },
            commit: root.may("commit").map(|c| c.parsed(commit, "a commit (40 hex digits)")).transpose()?,
            created: root.get("created")?.time()?,
            protocol: root.may("protocol").map(|p| p.number(json::LARGEST)).transpose()?,
            data: root.may("data").map(|d| data(&d)).transpose()?.unwrap_or_default(),
            parts,
            files,
        })
    }

    pub fn launcher(&self) -> Option<&File> {
        self.files.iter().find(|f| f.path.as_str() == self.platform.launcher())
    }

    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }
}

fn parts(field: &Field<'_>) -> Result<Vec<Part>, Refused> {
    let mut parts: Vec<Part> = Vec::new();
    for entry in field.list(MAX_PARTS)? {
        let part = entry.object()?;
        let id = part.get("id")?;
        let plain = |t: &str| {
            let good = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
            ((1..=MAX_PART_ID).contains(&t.len()) && t.bytes().all(good)).then(|| t.to_owned())
        };
        let name = id.parsed(plain, "1 to 32 of the characters a-z 0-9 -")?;
        if parts.iter().any(|p| p.id == name) {
            return Err(id.refused("declared twice"));
        }
        let flag = |name: &str| part.may(name).map(|f| f.flag()).transpose().map(Option::unwrap_or_default);
        parts.push(Part { id: name, required: part.get("required")?.flag()?, default: flag("default")? });
    }
    Ok(parts)
}

fn file(entry: &Field<'_>, platform: Platform, parts: &[Part]) -> Result<File, Refused> {
    let members = entry.object()?;
    let place = members.get("path")?;
    let path = FilePath::parse(place.text()?, platform).map_err(|why| place.refused(why))?;
    let part = members.get("part")?;
    if !parts.iter().any(|p| Ok(p.id.as_str()) == part.text()) {
        return Err(part.refused("not one of parts"));
    }
    let size = members.get("size")?.number(MAX_FILE)?;
    let flag = |name: &str| members.may(name).map(|f| f.flag()).transpose().map(Option::unwrap_or_default);
    let launcher = path.as_str() == platform.launcher();
    let (program, check) = (flag("program")? || launcher, flag("check")? || launcher);
    if check && !program {
        return Err(members.refused("check", "a file that is no program"));
    }
    let object = |of: &Members<'_>, method| -> Result<Object, Refused> {
        Ok(Object { method, hash: of.get("sha256")?.hash()?, size: of.get("size")?.number(size + MAX_OVER)? })
    };
    let whole = members.get("whole")?.object()?;
    if whole.get("method")?.text()? != Method::Zst.ending() {
        return Err(whole.refused("method", "not one this launcher knows (zst)"));
    }
    let mut patches = Vec::new();
    for patch in members.may("patches").map(|p| p.list(MAX_PATCHES)).transpose()?.unwrap_or_default() {
        let patch = patch.object()?;
        if patch.get("method")?.text()? == Method::Bsdiff.ending() {
            patches.push(Patch { from: patch.get("from")?.hash()?, object: object(&patch, Method::Bsdiff)? });
        }
    }
    let hash = members.get("sha256")?.hash()?;
    let part = part.text()?.to_owned();
    Ok(File { path, part, size, hash, program, check, whole: object(&whole, Method::Zst)?, patches })
}

fn whole(files: &[File], platform: Platform, parts: &[Part]) -> Result<(), String> {
    let launcher = files.iter().find(|f| f.path.as_str() == platform.launcher()).ok_or("no launcher")?;
    if !parts.iter().any(|p| p.id == launcher.part && p.required) {
        return Err("the launcher in a part that is not required".into());
    }
    let mut names = BTreeSet::new();
    let mut folders: BTreeMap<String, &str> = BTreeMap::new();
    for file in files {
        if !names.insert(file.path.key()) {
            return Err(format!("{} twice (without regard to case)", file.path));
        }
        for folder in file.path.folders() {
            if folders.insert(folder.to_ascii_lowercase(), folder).is_some_and(|before| before != folder) {
                return Err(format!("the folder {folder} written in two ways"));
            }
        }
    }
    if let Some(both) = folders.keys().find(|folder| names.contains(*folder)) {
        return Err(format!("{both} is a file and a folder"));
    }
    if files.iter().map(|f| f.size).sum::<u64>() > MAX_BUILD {
        return Err("more than 4 GiB in all".into());
    }
    Ok(())
}

fn data(field: &Field<'_>) -> Result<BTreeMap<Data, Formats>, Refused> {
    let named = field.object()?;
    let mut data = BTreeMap::new();
    for kind in Data::ALL {
        let Some(formats) = named.may(kind.name()) else { continue };
        let members = formats.object()?;
        let number = |name: &str| members.get(name)?.number(json::LARGEST);
        let formats =
            Formats { reads_from: number("reads_from")?, reads_to: number("reads_to")?, writes: number("writes")? };
        if formats.reads_from > formats.reads_to {
            return Err(members.refused("reads_to", "less than reads_from"));
        }
        data.insert(kind, formats);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Value;
    use crate::testkit::docs;

    const APP: &str = "app/a.txt";

    fn with_file(change: impl FnOnce(&mut json::Object)) -> Result<BuildList, Refused> {
        let mut file = docs::file(APP, b"text", "core");
        change(&mut file);
        with_files(vec![file])
    }

    fn with_files(files: Vec<json::Object>) -> Result<BuildList, Refused> {
        let launcher = docs::file(Platform::LinuxX64.launcher(), b"launcher", "core");
        changed(|list| {
            let files = std::iter::once(launcher).chain(files).map(Value::Object).collect();
            list.insert("files".into(), Value::List(files));
        })
    }

    fn changed(change: impl FnOnce(&mut json::Object)) -> Result<BuildList, Refused> {
        let mut object = docs::list("0.5.0", 217, Platform::LinuxX64, &[("project-avalanche", b"launcher", "core")]);
        change(&mut object);
        BuildList::read(&json::write(&object))
    }

    #[test]
    fn a_list_names_every_file() {
        let list = with_file(|_| ()).unwrap();
        assert_eq!((list.id.to_string().as_str(), list.files.len()), ("0.5.0 (build 217)", 2));
        let launcher = list.launcher().unwrap();
        assert!(launcher.program && launcher.check, "whatever the list says");
        for name in ["format", "type", "product", "platform", "line", "version", "build", "created", "parts", "files"] {
            assert_eq!(changed(|o| drop(o.remove(name))).unwrap_err(), Refused::new(name, "missing"));
        }
        for name in ["path", "part", "size", "sha256", "whole"] {
            assert_eq!(
                with_file(|f| drop(f.remove(name))).unwrap_err(),
                Refused::new(format!("files[1].{name}"), "missing")
            );
        }
        for (name, value) in [
            ("line", Value::from("dev")),
            ("version", "0.5.0-dev".into()),
            ("commit", "abc".into()),
            ("platform", "windows-x64".into()),
            ("parts", Value::List(Vec::new())),
            ("files", Value::List(Vec::new())),
            ("data", Value::List(Vec::new())),
        ] {
            assert!(changed(|o| drop(o.insert(name.into(), value))).is_err(), "{name}");
        }
    }

    #[test]
    fn a_file_keeps_its_bounds() {
        for (name, value) in [
            ("part", Value::from("server")),
            ("size", Value::Number(MAX_FILE + 1)),
            ("path", "app/../a".into()),
            ("check", Value::Flag(true)),
            ("sha256", "00".into()),
            ("whole", "zst".into()),
        ] {
            let shown = format!("{value:?}");
            assert!(with_file(|f| drop(f.insert(name.into(), value))).is_err(), "{name} {shown}");
        }
        let object = |method: &str, size: u64| {
            let hash = Hash::of(b"").to_string();
            Value::Object(json::Object::from([
                ("method".into(), method.into()),
                ("sha256".into(), hash.clone().into()),
                ("from".into(), hash.into()),
                ("size".into(), size.into()),
            ]))
        };
        let whole = |method: &str, size| with_file(|f| drop(f.insert("whole".into(), object(method, size))));
        assert!(whole("zst", 4 + MAX_OVER).is_ok());
        assert!(whole("zst", 5 + MAX_OVER).is_err());
        assert!(whole("xz", 4).is_err());
        let patches = |of: Vec<Value>| with_file(|f| drop(f.insert("patches".into(), Value::List(of))));
        let known = patches(vec![object("later", 1), object("bsdiff", 9)]).unwrap();
        assert_eq!(known.files[1].patches.len(), 1);
        assert!(patches(vec![object("bsdiff", 5 + MAX_OVER)]).is_err());
        assert!(patches(vec![object("bsdiff", 1); 17]).is_err());
    }

    #[test]
    fn names_one_folder_cannot_hold_are_refused() {
        let files = |paths: &[&str]| with_files(paths.iter().map(|p| docs::file(p, b"x", "core")).collect());
        assert!(files(&["app/a/x", "app/a/y", "app/ab"]).is_ok());
        for (paths, says) in [
            (&["app/a", "app/a"][..], "twice"),
            (&["app/a", "app/A"], "twice"),
            (&["app/a/x", "app/A/y"], "two ways"),
            (&["app/a", "app/a/x"], "file and a folder"),
            (&["app/A/x", "app/a"], "file and a folder"),
            (&["project-avalanche"], "twice"),
        ] {
            let why = files(paths).unwrap_err().why;
            assert!(why.contains(says), "{paths:?}: {why}");
        }
        let many: Vec<String> = (0..2000).map(|n| format!("app/{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(files(&many[..1999]).is_ok());
        assert!(files(&many).unwrap_err().why.contains("more than 2000"));
        let large = (0..5).map(|n| {
            let mut file = docs::file(&format!("app/{n}"), b"x", "core");
            file.insert("size".into(), Value::Number(MAX_FILE));
            file
        });
        assert!(with_files(large.collect()).unwrap_err().why.contains("more than 4 GiB"));
    }

    #[test]
    fn parts_are_declared_once() {
        let part = |id: &str, required: bool| {
            Value::Object(json::Object::from([("id".into(), id.into()), ("required".into(), required.into())]))
        };
        let with = |parts: Vec<Value>| changed(|o| drop(o.insert("parts".into(), Value::List(parts))));
        assert!(with(vec![part("core", true), part("server", false)]).is_ok());
        for bad in [
            vec![part("core", false)],
            vec![part("other", true)],
            vec![part("core", true), part("core", true)],
            vec![part("core", true), part("Server", false)],
            vec![part("core", true), part("", false)],
        ] {
            assert!(with(bad).is_err());
        }
    }
}
