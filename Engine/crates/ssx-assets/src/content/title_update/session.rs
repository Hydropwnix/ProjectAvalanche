use std::collections::BTreeMap;
use std::path::Path;

use ssx_formats::tu::TitleUpdatePackage;

use super::{LIST_FILE, MAX_PACKAGE_BYTES, TuEntry, TuSet};

const ID_CONTEXT: &str = "Project Avalanche 2026-11-28 title update id v1";

// PORT(choice): an installed update's folder walked to at most 4 096 entries and 16 folders deep (TU2, the largest
// update, installs 44 members 5 folders deep below `data/`; TU1 none); the console's title updates are mounted by the
// system from the signed package, which has no such folder.
const MAX_WALK_ENTRIES: usize = 4096;
const MAX_WALK_DEPTH: usize = 16;

// PORT(choice): the id hashes the update's executable delta and patch, the identity the session's check compares (two
// builds of one version have other ids); the console compared no title update between players: the system required the
// newest one before Xbox Live (the requirement itself is the service's, not in the executable; not decoded).
pub fn update_id(update: &TitleUpdatePackage<'_>, version: u32) -> [u8; 32] {
    id_of(version, update.xexp(), update.patch().map(ssx_formats::tu::PatchBig::data))
}

fn id_of(version: u32, xexp: &[u8], patch: Option<&[u8]>) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key(ID_CONTEXT);
    h.update(&version.to_be_bytes());
    h.update(&(xexp.len() as u64).to_be_bytes());
    h.update(xexp);
    match patch {
        Some(p) => {
            h.update(&[1]);
            h.update(&(p.len() as u64).to_be_bytes());
            h.update(p);
        }
        None => {
            h.update(&[0]);
        }
    }
    *h.finalize().as_bytes()
}

pub fn session_state(set: Option<&TuSet>, mounted_root: Option<&Path>) -> Result<Option<(u32, [u8; 32])>, String> {
    let entry = set.and_then(TuSet::mounted);
    match (entry, mounted_root) {
        (None, None) => Ok(None),
        (Some(e), Some(root)) if e.root == root => verify_installed(e).map(|id| Some((e.target_version, id))),
        (e, root) => Err(format!(
            "the title update read at the start ({}) is not the one the loaders read ({})",
            e.map_or_else(|| "none".to_string(), |e| e.root.display().to_string()),
            root.map_or_else(|| "none".to_string(), |r| r.display().to_string())
        )),
    }
}

pub fn problems(set: &TuSet) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(e) = &set.list_error {
        out.push(format!("{LIST_FILE}: {e}"));
    }
    for s in &set.skipped {
        let loaded = set.entries.iter().any(|e| e.folder == s.folder);
        if s.folder != LIST_FILE && !loaded {
            out.push(format!("{}: {}", s.folder, s.reason));
        }
    }
    for e in set.entries.iter().filter(|e| e.enabled && !e.ready) {
        out.push(format!("{}: enabled, but its extracted data is missing", e.folder));
    }
    out
}

pub fn verify_installed(entry: &TuEntry) -> Result<[u8; 32], String> {
    let package_path = entry.root.join("package");
    let bytes = crate::content::dlc::intake::read_file_at_most(&package_path, MAX_PACKAGE_BYTES)?;
    let update = TitleUpdatePackage::parse(&bytes).map_err(|e| format!("{}: {e}", package_path.display()))?;
    let version = update.target_version().map_err(|e| format!("{}: {e}", package_path.display()))?;
    let id = update_id(&update, version);
    if version != entry.target_version || id != entry.id {
        return Err(format!("{}: the package changed since it was read (restart)", entry.root.display()));
    }
    let mut files: Vec<(&str, &[u8])> = vec![("default.xexp", update.xexp())];
    let mut members: BTreeMap<String, &ssx_formats::big::BigEntry> = BTreeMap::new();
    if let Some(p) = update.patch() {
        files.push(("patch0.big", p.data()));
        members = p.members().iter().map(|m| (m.path(), m)).collect();
    }
    let decode = |m: &&ssx_formats::big::BigEntry| match update.patch() {
        Some(p) => {
            p.decode(m).map(std::borrow::Cow::into_owned).map_err(|e| format!("{}: {e}", package_path.display()))
        }
        None => Err(format!("{}: no patch0.big", package_path.display())),
    };
    let layout = Layout { files: &files, patch: update.patch().is_some(), members: &members, decode: &decode };
    check_folder(&entry.root, &layout)
        .map_err(|what| format!("{}: {what} (reinstall the title update)", entry.root.display()))?;
    Ok(id)
}

struct Layout<'a, M> {
    files: &'a [(&'a str, &'a [u8])],
    patch: bool,
    members: &'a BTreeMap<String, M>,
    decode: &'a dyn Fn(&M) -> Result<Vec<u8>, String>,
}

fn check_folder<M>(root: &Path, layout: &Layout<'_, M>) -> Result<(), String> {
    let top = read_dir_sorted(root)?;
    for (name, kind) in &top {
        match (name.as_str(), kind) {
            ("package", Kind::File) => {}
            ("data", Kind::Dir) if layout.patch => {}
            (n, Kind::File) if layout.files.iter().any(|(f, _)| *f == n) => {}
            (n, _) => return Err(format!("{n} is not the update's")),
        }
    }
    for (name, want) in layout.files.iter().copied().chain([("package", &[][..])]) {
        if !top.iter().any(|(n, k)| n == name && *k == Kind::File) {
            return Err(format!("{name} is missing"));
        }
        if name == "package" {
            continue;
        }
        let have = crate::content::dlc::intake::read_file_at_most(&root.join(name), want.len() as u64)?;
        if have != want {
            return Err(format!("{name} is not the package's"));
        }
    }
    if !layout.patch {
        return Ok(());
    }
    if !top.iter().any(|(n, k)| n == "data" && *k == Kind::Dir) {
        return Err("data/ is missing".into());
    }
    let (mut found, mut walked) = (0usize, 0usize);
    walk(&root.join("data"), "data", 0, &mut walked, &mut |rel, path| {
        let Some(member) = layout.members.get(rel) else {
            return Err(format!("{rel} is no member of its patch0.big"));
        };
        let want = (layout.decode)(member)?;
        let have = crate::content::dlc::intake::read_file_at_most(path, want.len() as u64)?;
        if have != want {
            return Err(format!("{rel} is not its patch0.big's member"));
        }
        found += 1;
        Ok(())
    })?;
    if found != layout.members.len() {
        let all = layout.members.len();
        return Err(format!("{} of its patch0.big's {all} members are missing", all - found));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    File,
    Dir,
}

fn read_dir_sorted(dir: &Path) -> Result<Vec<(String, Kind)>, String> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for e in read {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = e.path();
        let name = e.file_name().into_string().map_err(|_| format!("{}: a name that is not UTF-8", path.display()))?;
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let kind = if meta.file_type().is_symlink() {
            return Err(format!("{}: a link (an installed title update has none)", path.display()));
        } else if meta.is_dir() {
            Kind::Dir
        } else if meta.is_file() {
            Kind::File
        } else {
            return Err(format!("{}: neither a file nor a folder", path.display()));
        };
        out.push((name, kind));
        if out.len() > MAX_WALK_ENTRIES {
            return Err(format!("{}: more than {MAX_WALK_ENTRIES} entries", dir.display()));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn walk(
    dir: &Path,
    rel: &str,
    depth: usize,
    walked: &mut usize,
    file: &mut dyn FnMut(&str, &Path) -> Result<(), String>,
) -> Result<(), String> {
    if depth >= MAX_WALK_DEPTH {
        return Err(format!("{}: more than {MAX_WALK_DEPTH} folders deep", dir.display()));
    }
    for (name, kind) in read_dir_sorted(dir)? {
        *walked += 1;
        if *walked > MAX_WALK_ENTRIES {
            return Err(format!("{}: more than {MAX_WALK_ENTRIES} entries", dir.display()));
        }
        let (path, below) = (dir.join(&name), format!("{rel}/{name}"));
        match kind {
            Kind::File => file(&below, &path)?,
            Kind::Dir => walk(&path, &below, depth + 1, walked, file)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
