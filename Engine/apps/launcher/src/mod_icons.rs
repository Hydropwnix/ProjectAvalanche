use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ssx_modindex::Media;

use crate::mods_index::{self, Addresses, Http, MAX_MEDIA_BYTES, Picture};

pub const DIR: &str = "mod-icons";
pub const MAP: &str = "icons.toml";
pub const FORMAT: u32 = 1;
pub const MAX_MAP_BYTES: u64 = 256 << 10;
pub const MAX_ICONS: usize = crate::mods_record::MAX_RECORDS;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MapFile {
    format: u32,
    #[serde(default)]
    icon: Vec<Entry>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    repo_id: u64,
    file: String,
    width: u32,
    height: u32,
}

pub fn dir(app_dir: &Path) -> PathBuf {
    app_dir.join("LauncherCache").join(DIR)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    map: BTreeMap<u64, Media>,
}

impl Kept {
    pub fn read(app_dir: &Path) -> (Self, Option<String>) {
        let path = dir(app_dir).join(MAP);
        match ssx_files::open_plain(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Ok(None) => (Self::default(), Some(format!("{MAP}: not a plain file"))),
            Ok(Some(file)) => match capped(file, MAX_MAP_BYTES).and_then(|bytes| Self::parse(&bytes)) {
                Ok(kept) => (kept, None),
                Err(e) => (Self::default(), Some(format!("{MAP}: {e}"))),
            },
            Err(e) => (Self::default(), Some(format!("{MAP}: {e}"))),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_MAP_BYTES {
            return Err(format!("over {MAX_MAP_BYTES} bytes"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
        let parsed: MapFile = toml::from_str(text).map_err(|e| ssx_core::text::message(e.message()).to_string())?;
        if parsed.format != FORMAT {
            return Err(format!("format {}; this launcher reads {FORMAT}", parsed.format));
        }
        if parsed.icon.len() > MAX_ICONS {
            return Err(format!("{} icons (at most {MAX_ICONS})", parsed.icon.len()));
        }
        let mut map = BTreeMap::new();
        for (i, e) in parsed.icon.into_iter().enumerate() {
            let media = Media { file: e.file, width: e.width, height: e.height };
            check(e.repo_id, &media).map_err(|why| format!("icon {i}: {why}"))?;
            if map.insert(e.repo_id, media).is_some() {
                return Err(format!("icon {i}: a project is named twice"));
            }
        }
        Ok(Self { map })
    }

    pub fn get(&self, repo_id: u64) -> Option<&Media> {
        self.map.get(&repo_id)
    }

    pub fn insert(&mut self, repo_id: u64, media: Media) {
        self.map.insert(repo_id, media);
    }

    fn to_toml(&self) -> String {
        let icon = self.map.iter().map(|(&repo_id, m)| Entry {
            repo_id,
            file: m.file.clone(),
            width: m.width,
            height: m.height,
        });
        toml::to_string(&MapFile { format: FORMAT, icon: icon.collect() }).unwrap_or_default()
    }
}

fn check(repo_id: u64, media: &Media) -> Result<(), String> {
    if repo_id == 0 {
        return Err("no repository id".into());
    }
    if !media_name(&media.file) {
        return Err("not a media name".into());
    }
    let side = 16..=4_096;
    if !side.contains(&media.width) || !side.contains(&media.height) {
        return Err(format!("{} x {} px is not 16 … 4 096 a side", media.width, media.height));
    }
    Ok(())
}

fn media_name(file: &str) -> bool {
    file.len() == 69
        && file.ends_with(".webp")
        && file.as_bytes()[..64].iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

fn capped(file: std::fs::File, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("over {max} bytes"));
    }
    Ok(bytes)
}

fn same_bytes(bytes: &[u8], media: &Media) -> Result<(), String> {
    let got: [u8; 32] = Sha256::digest(bytes).into();
    if !media_name(&media.file) || mods_index::hex(&got) != media.file[..64] {
        return Err("the file's bytes are not the ones its name says".into());
    }
    Ok(())
}

pub fn load(app_dir: &Path, media: &Media) -> Result<Picture, String> {
    if !media_name(&media.file) {
        return Err("not a media name".into());
    }
    let path = dir(app_dir).join(&media.file);
    let file = match ssx_files::open_plain(&path) {
        Ok(Some(file)) => file,
        Ok(None) => return Err("not a plain file".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("not kept".into()),
        Err(e) => return Err(e.to_string()),
    };
    let bytes = capped(file, MAX_MEDIA_BYTES)?;
    same_bytes(&bytes, media)?;
    mods_index::decode_media(&bytes, media)
}

pub fn store(app_dir: &Path, repo_id: u64, media: &Media, bytes: &[u8], keep: &BTreeSet<u64>) -> Result<(), String> {
    check(repo_id, media)?;
    same_bytes(bytes, media)?;
    let folder = dir(app_dir);
    let options = ssx_files::Options::new();
    ssx_files::create_dir_all(&folder).map_err(|e| e.to_string())?;
    ssx_files::replace(&folder.join(&media.file), bytes, &options).map_err(|e| format!("{}: {e}", media.file))?;
    let (mut kept, _damaged) = Kept::read(app_dir);
    kept.map.retain(|id, _| keep.contains(id));
    kept.insert(repo_id, media.clone());
    if kept.map.len() > MAX_ICONS {
        return Err(format!("more than {MAX_ICONS} icons"));
    }
    ssx_files::replace(&folder.join(MAP), kept.to_toml().as_bytes(), &options).map_err(|e| format!("{MAP}: {e}"))?;
    prune(&folder, &kept);
    Ok(())
}

fn prune(folder: &Path, kept: &Kept) {
    let named: BTreeSet<&str> = kept.map.values().map(|m| m.file.as_str()).collect();
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(name) = name.to_str()
            && media_name(name)
            && !named.contains(name)
            && let Err(e) = std::fs::remove_file(entry.path())
        {
            ssx_core::eprintln!("mod icons: {name} is not deleted: {e}");
        }
    }
}

pub fn fetch_and_keep(
    http: &dyn Http,
    addresses: &Addresses,
    app_dir: &Path,
    (repo_id, media): (u64, &Media),
    keep: &BTreeSet<u64>,
) -> Result<(Picture, Option<String>), String> {
    let (bytes, picture) = mods_index::fetch_media_bytes(http, addresses, media)?;
    let note = store(app_dir, repo_id, media, &bytes, keep).err();
    Ok((picture, note))
}

pub struct Read {
    pub kept: Kept,
    pub note: Option<String>,
    pub pictures: Vec<(u64, Media, Result<Picture, String>)>,
}

pub fn read_all(app_dir: &Path, wanted: &BTreeSet<u64>) -> Read {
    let (kept, note) = Kept::read(app_dir);
    let pictures = wanted
        .iter()
        .filter_map(|&id| kept.get(id).map(|m| (id, m.clone())))
        .map(|(id, media)| {
            let picture = load(app_dir, &media);
            (id, media, picture)
        })
        .collect();
    Read { kept, note, pictures }
}

#[cfg(test)]
pub(crate) mod tests;
