use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use ssx_update::json::{self, LARGEST, Members, Value};
use ssx_update::keys::{KeyList, MAX_KEYS};
use ssx_update::list::{BuildList, MAX_LIST};
use ssx_update::pointer::{Base, MAX_POINTER, Pair, Pointer};
use ssx_update::signed::{MAX_BLOCK, PublicKey, open};
#[cfg(not(ssx_update_test_server))]
use ssx_update::trusted::ROOT_KEYS;
use ssx_update::types::{Channel, Hash, Platform};

use crate::ADDRESSES;

pub const SETTINGS: &str = "publisher.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RootKeys {
    Pair([String; 2]),
    #[cfg(ssx_update_test_server)]
    Own,
}

impl RootKeys {
    pub(crate) fn built_in() -> Self {
        #[cfg(not(ssx_update_test_server))]
        return Self::Pair(ROOT_KEYS.map(str::to_owned));
        #[cfg(ssx_update_test_server)]
        Self::Own
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub root_keys: [String; 2],
    pub stolen_root_keys: Vec<String>,
    pub bases: Vec<String>,
    pub source: String,
}

impl Settings {
    pub(crate) fn read(bytes: &[u8], required: &RootKeys) -> Result<Self> {
        let object = json::read(bytes)?;
        let root = Members::root(&object);
        ensure!(root.get("format")?.number(1)? == 1, "format: not 1");
        let texts = |name: &str, max: usize| -> Result<Vec<String>> {
            Ok(match root.may(name) {
                Some(field) => {
                    field.list(max)?.iter().map(|f| f.text().map(str::to_owned)).collect::<Result<_, _>>()?
                }
                None => Vec::new(),
            })
        };
        let root_keys: [String; 2] =
            texts("root_keys", 2)?.try_into().map_err(|_| anyhow!("root_keys: not two keys"))?;
        let stolen_root_keys = texts("stolen_root_keys", 16)?;
        for key in root_keys.iter().chain(&stolen_root_keys) {
            ensure!(PublicKey::parse(key).is_some(), "{key}: no public key of minisign");
        }
        ensure!(root_keys[0] != root_keys[1], "root_keys: twice the same key");
        match required {
            RootKeys::Pair(pair) => {
                let same =
                    pair.iter().all(|key| root_keys.contains(key)) && root_keys.iter().all(|key| pair.contains(key));
                ensure!(same, "root_keys: not the keys the launcher is built with");
            }
            #[cfg(ssx_update_test_server)]
            RootKeys::Own => {}
        }
        let bases = texts("bases", 8)?;
        ensure!(!bases.is_empty(), "bases: no address");
        for base in &bases {
            ensure!(Base::parse(base, ADDRESSES).is_some(), "{base}: no https address with one {{build}} in its path");
        }
        let source = root.get("source")?.text()?.to_owned();
        Ok(Self { root_keys, stolen_root_keys, bases, source })
    }

    pub fn roots(&self) -> Vec<PublicKey> {
        let good = self.root_keys.iter().filter(|key| !self.stolen_root_keys.contains(key));
        good.filter_map(|key| PublicKey::parse(key)).collect()
    }

    fn roots_ever(&self) -> Vec<PublicKey> {
        self.root_keys.iter().chain(&self.stolen_root_keys).filter_map(|key| PublicKey::parse(key)).collect()
    }
}

#[derive(Clone, Debug)]
pub struct Listed {
    pub list: BuildList,
    pub bytes: Vec<u8>,
    pub hash: Hash,
    pub roots: Vec<String>,
    pub data: Vec<String>,
}

impl Listed {
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
        ensure!(bytes.len() <= MAX_LIST, "larger than a launcher reads");
        let list = BuildList::read(&bytes)?;
        let object = json::read(&bytes)?;
        let text = |key: &Value| match key {
            Value::Text(key) => Ok(key.clone()),
            _ => bail!("roots: not all texts"),
        };
        let roots = match object.get("roots") {
            Some(Value::List(keys)) => keys.iter().map(text).collect::<Result<_>>()?,
            Some(_) => bail!("roots: no list"),
            None => Vec::new(),
        };
        let data = match object.get("data") {
            Some(Value::Object(data)) => data.keys().cloned().collect(),
            _ => Vec::new(),
        };
        Ok(Self { hash: Hash::of(&bytes), list, bytes, roots, data })
    }

    pub fn key(&self) -> (u16, Platform) {
        (self.list.id.build, self.list.platform)
    }
}

#[derive(Clone, Debug)]
pub struct Pointed {
    pub pointer: Pointer,
    pub file: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Record {
    pub folder: PathBuf,
    pub settings: Settings,
    pub key_lists: Vec<(KeyList, Vec<u8>)>,
    pub pointers: BTreeMap<(Channel, Platform), Vec<Pointed>>,
    pub lists: BTreeMap<(u16, Platform), Listed>,
}

impl Record {
    pub fn read(folder: &Path) -> Result<Self> {
        Self::read_as(folder, &RootKeys::built_in())
    }

    pub(crate) fn read_as(folder: &Path, required: &RootKeys) -> Result<Self> {
        let settings = folder.join(SETTINGS);
        let settings =
            Settings::read(&bytes(&settings, 64 * 1024)?, required).with_context(|| settings.display().to_string())?;
        let mut record = Self {
            folder: folder.to_path_buf(),
            settings,
            key_lists: Vec::new(),
            pointers: BTreeMap::new(),
            lists: BTreeMap::new(),
        };
        let roots = record.settings.roots_ever();
        for (name, file) in files(&record.keys_folder(), MAX_KEYS + MAX_BLOCK)? {
            let list = open(&file, &roots, MAX_KEYS).and_then(KeyList::read).with_context(|| name.clone())?;
            ensure!(name == key_list_name(&list), "{name}: the counter is {}", list.counter);
            record.key_lists.push((list, file));
        }
        record.key_lists.sort_by_key(|(list, _)| list.counter);
        for (channel, platform) in channels() {
            let folder = record.pointers_folder(channel, platform);
            let mut all = Vec::new();
            for (name, file) in files(&folder, MAX_POINTER + MAX_BLOCK)? {
                let at = || format!("{}/{name}", folder.display());
                let pointed = record.pointed(channel, platform, file).with_context(at)?;
                ensure!(name == pointer_name(pointed.pointer.pair), "{}: the pair is another", at());
                all.push(pointed);
            }
            all.sort_by_key(|pointed| pointed.pointer.pair);
            record.pointers.insert((channel, platform), all);
        }
        for (name, file) in files(&record.lists_folder(), MAX_LIST)? {
            let listed = Listed::read(file).with_context(|| name.clone())?;
            ensure!(name == list_name(listed.key()), "{name}: the list of another build or system");
            let named = record.all_pointers().any(|pointer| pointer.list == listed.hash);
            ensure!(named, "{name}: no pointer names this list");
            record.lists.insert(listed.key(), listed);
        }
        for pointer in record.all_pointers() {
            let key = (pointer.id.build, pointer.platform);
            let right = record.lists.get(&key).is_some_and(|listed| listed.hash == pointer.list);
            ensure!(right, "{}: missing, or another list than a pointer names", list_name(key));
        }
        Ok(record)
    }

    pub fn pointed(&self, channel: Channel, platform: Platform, file: Vec<u8>) -> Result<Pointed> {
        let mut keys = self.key_lists.iter().rev().filter_map(|(list, _)| list.channel(channel));
        let found = keys.find_map(|keys| {
            let document = open(&file, &keys.keys, MAX_POINTER).ok()?;
            Pointer::read(document, ADDRESSES).ok().filter(|pointer| pointer.pair.epoch == keys.epoch)
        });
        let pointer = found.context("no pointer, or not signed by a key of its epoch")?;
        ensure!((pointer.channel, pointer.platform) == (channel, platform), "the pointer of another channel or system");
        Ok(Pointed { pointer, file })
    }

    pub fn keys(&self) -> Option<&KeyList> {
        self.key_lists.last().map(|(list, _)| list)
    }

    pub fn all_pointers(&self) -> impl Iterator<Item = &Pointer> {
        self.pointers.values().flatten().map(|pointed| &pointed.pointer)
    }

    pub fn pointers_of(&self, channel: Channel, platform: Platform) -> impl DoubleEndedIterator<Item = &Pointer> {
        self.pointers.get(&(channel, platform)).into_iter().flatten().map(|pointed| &pointed.pointer)
    }

    pub fn current(&self, channel: Channel, platform: Platform) -> Option<&Pointer> {
        self.pointers_of(channel, platform).next_back()
    }

    pub fn next_counter(&self, channel: Channel, platform: Platform, epoch: u64) -> u64 {
        let last = self.current(channel, platform).filter(|pointer| pointer.pair.epoch == epoch);
        last.map_or(1, |pointer| (pointer.pair.counter + 1).min(LARGEST))
    }

    pub fn keys_folder(&self) -> PathBuf {
        self.folder.join("record/keys")
    }

    pub fn pointers_folder(&self, channel: Channel, platform: Platform) -> PathBuf {
        self.folder.join("record/pointers").join(channel.name()).join(platform.name())
    }

    pub fn lists_folder(&self) -> PathBuf {
        self.folder.join("record/lists")
    }
}

pub const SERVED_KEYS: &str = "v1/keys.signed";

pub fn served(channel: Channel, platform: Platform) -> String {
    format!("v1/{}/{}.signed", channel.name(), platform.name())
}

pub fn channels() -> impl Iterator<Item = (Channel, Platform)> {
    Channel::ALL.into_iter().flat_map(|channel| Platform::ALL.into_iter().map(move |platform| (channel, platform)))
}

pub fn key_list_name(list: &KeyList) -> String {
    format!("{}.signed", list.counter)
}

pub fn pointer_name(pair: Pair) -> String {
    format!("{}-{}.signed", pair.epoch, pair.counter)
}

pub fn list_name((build, platform): (u16, Platform)) -> String {
    format!("{build}-{}.json", platform.name())
}

pub fn bytes(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let read = ssx_update::disk::bytes(path, limit as u64).with_context(|| path.display().to_string())?;
    read.with_context(|| format!("{}: no such file, or larger than {limit} bytes", path.display()))
}

pub fn list_of(folder: &Path, platform: Platform) -> Result<Listed> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).with_context(|| folder.display().to_string())? {
        let path = entry.with_context(|| folder.display().to_string())?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()).filter(|name| name.ends_with(".json")) else {
            continue;
        };
        let listed = Listed::read(bytes(&path, MAX_LIST)?).with_context(|| name.to_owned())?;
        ensure!(name == format!("{}.json", listed.hash), "{name}: named by another hash than its own");
        found.extend((listed.list.platform == platform).then_some(listed));
    }
    ensure!(found.len() == 1, "{}: not one build list of {}", folder.display(), platform.name());
    Ok(found.swap_remove(0))
}

pub fn files(folder: &Path, limit: usize) -> Result<Vec<(String, Vec<u8>)>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| folder.display().to_string()),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| folder.display().to_string())?;
        let name = entry.file_name().into_string().map_err(|name| anyhow!("{name:?}: not UTF-8"))?;
        files.push((name, bytes(&entry.path(), limit)?));
    }
    files.sort();
    Ok(files)
}
