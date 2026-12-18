use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::folder::{INDEX_FILE, read_text, verify_index};
use super::rows::ROWS_FILE;
use super::setup::{MARKER, SETUP_LOCK, big_root, disc_root, marker, safe_relative};

pub const RECORDS: [&str; 4] = [ROWS_FILE, INDEX_FILE, MARKER, SETUP_LOCK];

// PORT(choice): a member of the port's marker setup.json, `"deleting": true`, written before a deletion's first file
// goes; with it and no list left the folder holds nothing of the setup's. The console read the disc in place and had
// no unpacked game data to delete.
pub const DELETING: &str = "deleting";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned {
    pub folder: PathBuf,
    pub files: BTreeMap<PathBuf, u64>,
    pub folders: BTreeSet<PathBuf>,
    pub records: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoList {
    Missing,
    NotOurs,
    Unreadable(String),
}

impl Owned {
    // PORT(choice): only what the setup's own lists name (content.tsv, setup-rows.tsv, both strict), in a folder with
    // its marker setup.json, in real folders and never through a link; a folder without a list that reads gives none.
    // The console read the disc in place and had no unpacked game data.
    pub fn of(data: &Path) -> Result<Self, NoList> {
        let folder = fs::canonicalize(data).ok().filter(|folder| folder.is_dir()).ok_or(NoList::Missing)?;
        let deleting = match marker(&folder) {
            Ok(Some(marker)) if marker["format"].is_u64() => marker[DELETING] == serde_json::Value::Bool(true),
            _ => return Err(NoList::NotOurs),
        };
        let mut paths = BTreeSet::new();
        let mut lists = 0;
        for name in [INDEX_FILE, ROWS_FILE] {
            let Some(text) = read_text(&folder, name).map_err(NoList::Unreadable)? else { continue };
            let index = verify_index(&text, None).map_err(NoList::Unreadable)?;
            paths.extend(index.entries.into_keys());
            lists += 1;
        }
        let unpacked = [big_root(&folder), disc_root(&folder)].iter().any(|dir| fs::symlink_metadata(dir).is_ok());
        if lists == 0 && unpacked && !deleting {
            return Err(NoList::Unreadable(format!("{INDEX_FILE} is missing")));
        }
        let mut real = BTreeMap::from([(PathBuf::new(), true)]);
        let mut files = BTreeMap::new();
        for path in paths {
            let Some(path) = safe_relative(&path) else { continue };
            let reached = path.parent().is_some_and(|dir| is_real(&folder, dir, &mut real));
            match fs::symlink_metadata(folder.join(&path)) {
                Ok(meta) if reached && meta.is_file() => drop(files.insert(path, meta.len())),
                _ => {}
            }
        }
        let folders = real.into_iter().filter(|(dir, real)| *real && !dir.as_os_str().is_empty());
        let folders = folders.map(|(dir, _)| dir).collect();
        let there = |name: &&str| fs::symlink_metadata(folder.join(name)).is_ok_and(|meta| meta.is_file());
        Ok(Self { files, folders, records: RECORDS.into_iter().filter(there).collect(), folder })
    }

    pub fn bytes(&self) -> u64 {
        self.files.values().sum()
    }

    pub fn is_alone(&self) -> std::io::Result<bool> {
        let mut dirs = vec![PathBuf::new()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(self.folder.join(&dir))? {
                let entry = entry?;
                let (path, kind) = (dir.join(entry.file_name()), entry.file_type()?);
                if kind.is_dir() && self.folders.contains(&path) {
                    dirs.push(path);
                } else if !self.files.contains_key(&path) && !RECORDS.iter().any(|name| path == Path::new(name)) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn is_real(folder: &Path, dir: &Path, known: &mut BTreeMap<PathBuf, bool>) -> bool {
    if let Some(real) = known.get(dir) {
        return *real;
    }
    let above = dir.parent().is_some_and(|above| is_real(folder, above, known));
    let real = above && fs::symlink_metadata(folder.join(dir)).is_ok_and(|meta| meta.is_dir());
    known.insert(dir.to_path_buf(), real);
    real
}

#[cfg(test)]
mod tests;
