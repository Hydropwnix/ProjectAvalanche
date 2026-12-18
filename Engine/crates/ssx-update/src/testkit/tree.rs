use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{docs, patches};
use crate::disk::{Folder, Found, Patient, Real, look};
use crate::error::Error;
use crate::json;
use crate::list::{BuildList, Object, Part};
use crate::plan::{Builds, Plan, plan};
use crate::record::State;
use crate::stage::Supply;
use crate::types::{Channel, Hash, Platform};

pub type Entry<'a> = (&'a str, &'a [u8], &'a str);

#[derive(Clone, Debug)]
pub struct Build {
    pub list: BuildList,
    pub bytes: Vec<u8>,
    pub objects: BTreeMap<String, Vec<u8>>,
    files: Vec<(PathBuf, Vec<u8>, bool)>,
}

impl Build {
    pub fn new(version: &str, build: u16, files: &[Entry<'_>]) -> Self {
        Self::on(Platform::LinuxX64, version, build, files)
    }

    pub fn on(platform: Platform, version: &str, build: u16, files: &[Entry<'_>]) -> Self {
        let mut object = docs::list(version, build, platform, files);
        if let Some(json::Value::List(entries)) = object.get_mut("files") {
            for (entry, (path, bytes, _)) in entries.iter_mut().zip(files) {
                let json::Value::Object(entry) = entry else { continue };
                let name = path.rsplit('/').next().unwrap_or_default();
                let program = !name.contains('.') || name.ends_with(".exe");
                entry.insert("program".into(), program.into());
                let runs = [&b"#!"[..], b"\x7fELF", b"MZ"].iter().any(|start| bytes.starts_with(start));
                entry.insert("check".into(), (program && runs && !name.starts_with("ssx-")).into());
            }
        }
        let bytes = json::write(&object);
        let list = BuildList::read(&bytes).expect("a test build");
        let packed = files.iter().map(|(_, bytes, _)| docs::packed(bytes));
        let objects = packed.map(|object| (format!("{}.zst", Hash::of(&object)), object)).collect();
        let files = list.files.iter().zip(files);
        let files = files.map(|(f, (_, bytes, _))| (f.path.under(Path::new("")), bytes.to_vec(), f.program)).collect();
        Self { list, bytes, objects, files }
    }

    pub fn with_patches(self, old: &Self, make: impl Fn(&str, &[u8], &[u8]) -> Vec<u8>) -> Self {
        let mut object = json::read(&self.bytes).expect("a list");
        let (mut objects, files) = (self.objects, self.files);
        if let Some(json::Value::List(entries)) = object.get_mut("files") {
            for (entry, (path, new, _)) in entries.iter_mut().zip(&files) {
                let json::Value::Object(entry) = entry else { continue };
                let before = old.files.iter().find(|(p, bytes, _)| p == path && bytes != new);
                let Some((_, before, _)) = before else { continue };
                let patch = make(&path.to_string_lossy(), before, new);
                if patch.len() >= docs::packed(new).len() {
                    continue;
                }
                let members = [
                    ("from", Hash::of(before).to_string().into()),
                    ("method", "bsdiff".into()),
                    ("sha256", Hash::of(&patch).to_string().into()),
                    ("size", json::Value::Number(patch.len() as u64)),
                ];
                let members = members.map(|(name, value)| (name.to_owned(), value)).into_iter().collect();
                entry.insert("patches".into(), json::Value::List(vec![json::Value::Object(members)]));
                objects.insert(format!("{}.bsdiff", Hash::of(&patch)), patch);
            }
        }
        let bytes = json::write(&object);
        Self { list: BuildList::read(&bytes).expect("a test build"), bytes, objects, files }
    }

    pub fn patched_from(self, old: &Self) -> Self {
        self.with_patches(old, |_, before, new| patches::made(before, new))
    }

    pub fn hash(&self) -> Hash {
        Hash::of(&self.bytes)
    }

    pub fn unpack(&self, folder: &Path) {
        for (path, bytes, program) in &self.files {
            write(&folder.join(path), bytes, *program);
        }
    }

    pub fn install(&self, folder: &Folder, channel: Channel) {
        self.unpack(folder.root());
        write(&folder.installed(), &self.bytes, false);
        let mut state = State::default();
        state.set_channel(Some((channel, &self.hash().to_string())));
        state.save(&Real, &folder.state()).expect("a state");
    }

    pub fn plan_from(
        &self,
        folder: &Folder,
        old: Option<&Build>,
        wanted: &dyn Fn(&Part) -> bool,
    ) -> Result<Plan, Error> {
        plan(Builds { folder, new: &self.list, old: old.map(|old| &old.list), kept: None, other: None, wanted })
    }
}

pub fn write(path: &Path, bytes: &[u8], program: bool) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
    std::fs::write(path, bytes).expect("a test file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if program { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("its permissions");
    }
    #[cfg(not(unix))]
    let _ = program;
}

pub struct Store<'a> {
    pub folder: &'a Folder,
    pub builds: Vec<&'a Build>,
    pub asked: std::cell::RefCell<Vec<String>>,
}

impl<'a> Store<'a> {
    pub fn new(folder: &'a Folder, builds: Vec<&'a Build>) -> Self {
        Self { folder, builds, asked: Default::default() }
    }
}

impl Supply for Store<'_> {
    fn object(&self, object: &Object) -> Result<PathBuf, Error> {
        let name = object.name();
        self.asked.borrow_mut().push(name.clone());
        let bytes = self.builds.iter().find_map(|b| b.objects.get(&name));
        let bytes = bytes.ok_or_else(|| Error::Download { object: name.clone(), tries: Vec::new() })?;
        let path = self.folder.objects().join(name);
        std::fs::write(&path, bytes)?;
        Ok(path)
    }

    fn stopped(&self) -> bool {
        false
    }

    fn written(&self, _: u64) {}

    fn instead(&self, _: &Object, _: &Object) {}
}

pub fn quick(files: &dyn crate::disk::Files) -> Patient<'_> {
    Patient { files, pause: std::time::Duration::ZERO }
}

pub fn picture(folder: &Folder) -> BTreeMap<String, String> {
    let mut picture = BTreeMap::new();
    files(folder.root(), "", &mut picture);
    picture.retain(|path, _| !path.starts_with("update/") || path == "update/installed.json");
    let state = State::load(&folder.state()).ok().and_then(|s| s.here());
    if let Some((channel, of)) = state.as_ref().and_then(State::whose) {
        picture.insert("channel".into(), format!("{} of {of}", channel.name()));
    }
    picture
}

pub fn files(at: &Path, name: &str, into: &mut BTreeMap<String, String>) {
    let mut entries: Vec<_> = std::fs::read_dir(at).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    if entries.is_empty() && !name.is_empty() {
        into.insert(name.to_owned(), "an empty folder".into());
    }
    for entry in entries {
        let path = entry.path();
        let name = format!("{name}{}", entry.file_name().to_string_lossy());
        match look(&path).expect("readable") {
            Found::Folder => files(&path, &format!("{name}/"), into),
            Found::File(_) => {
                let hash = crate::disk::hash(&path).expect("readable").expect("a file");
                into.insert(name, format!("{hash}{}", if crate::disk::may_run(&path) { " runs" } else { "" }));
            }
            Found::Other => drop(into.insert(name, "a link".into())),
            Found::Nothing => {}
        }
    }
}
