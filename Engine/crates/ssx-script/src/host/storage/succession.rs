use std::collections::BTreeMap;
use std::path::Path;

use cap_std::fs::Dir;

use super::{Store, StoreFile, entry_size, write_file};
use crate::host::limits::StorageCaps;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreMerge {
    pub moves: Vec<(String, String)>,
    pub left: Vec<(String, String, String)>,
}

fn existing(root: &Path, package: &str, file: StoreFile, caps: &StorageCaps) -> Result<Option<Store>, String> {
    let is_dir = std::fs::symlink_metadata(root.join(package)).is_ok_and(|m| m.is_dir());
    if !is_dir {
        return Ok(None);
    }
    let store = Store::open_file(root, package, file, caps);
    match &store.unavailable {
        Some(why) => Err(format!("{package}: {why}")),
        None => Ok(Some(store)),
    }
}

pub fn plan(
    root: &Path,
    file: StoreFile,
    new: &str,
    olds: &[String],
    caps: &StorageCaps,
) -> Result<StoreMerge, String> {
    let target = existing(root, new, file, caps)?;
    let mut held: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();
    let (mut keys, mut bytes) = (0, 0);
    if let Some(t) = &target {
        for (k, v) in &t.map {
            held.insert(k.clone(), (new.to_string(), v.clone()));
        }
        (keys, bytes) = (t.map.len(), t.bytes);
    }
    let mut merge = StoreMerge::default();
    for old in olds {
        let Some(store) = existing(root, old, file, caps)? else { continue };
        for (k, v) in &store.map {
            match held.get(k) {
                Some((owner, same)) if owner == new && same == v => {
                    merge.moves.push((old.clone(), k.clone()));
                    continue;
                }
                Some((owner, _)) => {
                    return Err(format!("the stored value {k} of {old} and of {owner} would be one ({})", file.name()));
                }
                None => {}
            }
            held.insert(k.clone(), (old.clone(), v.clone()));
            let size = entry_size(k, v);
            if keys + 1 > caps.keys || bytes + size > caps.bytes {
                let why = format!("{new} holds {} keys and {} bytes at most ({})", caps.keys, caps.bytes, file.name());
                merge.left.push((old.clone(), k.clone(), why));
                continue;
            }
            (keys, bytes) = (keys + 1, bytes + size);
            merge.moves.push((old.clone(), k.clone()));
        }
    }
    Ok(merge)
}

pub struct StoreWrite {
    pub package: String,
    dir: Dir,
    file: StoreFile,
    bytes: Vec<u8>,
}

impl StoreWrite {
    pub fn write(&self) -> Result<(), String> {
        write_file(&self.dir, self.file, &self.bytes)
            .map_err(|e| format!("{}: {}: {e}", self.package, self.file.name()))
    }
}

impl std::fmt::Debug for StoreWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StoreWrite({} {}, {} bytes)", self.package, self.file.name(), self.bytes.len())
    }
}

pub fn writes(
    root: &Path,
    file: StoreFile,
    new: &str,
    olds: &[String],
    caps: &StorageCaps,
) -> Result<(usize, Vec<StoreWrite>), String> {
    let merge = plan(root, file, new, olds, caps)?;
    if merge.moves.is_empty() {
        return Ok((0, Vec::new()));
    }
    std::fs::create_dir_all(root).map_err(|e| format!("the storage folder cannot be made: {e}"))?;
    let mut target = Store::open_file(root, new, file, caps);
    if let Some(why) = &target.unavailable {
        return Err(format!("{new}: {why}"));
    }
    let mut olds_open: BTreeMap<String, Store> = BTreeMap::new();
    for (old, key) in &merge.moves {
        if !olds_open.contains_key(old) {
            let store = existing(root, old, file, caps)?.ok_or_else(|| format!("{old}: its store went"))?;
            olds_open.insert(old.clone(), store);
        }
        let value = olds_open[old].map.get(key).cloned().ok_or_else(|| format!("{old}: {key} went"))?;
        if target.map.get(key) != Some(&value) {
            target.bytes += entry_size(key, &value);
            target.map.insert(key.clone(), value);
        }
    }
    for (old, key) in &merge.moves {
        if let Some(store) = olds_open.get_mut(old)
            && let Some(v) = store.map.remove(key)
        {
            store.bytes -= entry_size(key, &v);
        }
    }
    let whole = |store: &Store, who: &str| -> Result<StoreWrite, String> {
        let (dir, bytes) = store.snapshot().ok_or_else(|| format!("{who}: its {} cannot be written", file.name()))?;
        Ok(StoreWrite { package: who.to_string(), dir, file, bytes })
    };
    let mut out = vec![whole(&target, new)?];
    for (old, store) in &olds_open {
        out.push(whole(store, old)?);
    }
    Ok((merge.moves.len(), out))
}

pub fn apply(root: &Path, file: StoreFile, new: &str, olds: &[String], caps: &StorageCaps) -> Result<usize, String> {
    let (moved, writes) = writes(root, file, new, olds, caps)?;
    for w in &writes {
        w.write()?;
    }
    Ok(moved)
}

#[cfg(test)]
mod tests;
