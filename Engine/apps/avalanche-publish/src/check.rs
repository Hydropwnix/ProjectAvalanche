use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufReader, Cursor};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use ssx_update::disk::{Found, hash, look};
use ssx_update::list::{MAX_LIST, Object};
use ssx_update::patch::{self, Patching};
use ssx_update::types::{Hash, Platform};

use crate::make::{Job, MOST_PERCENT, run, unpacked};
use crate::record::{Listed, bytes};
use crate::{MAX_OBJECTS, duties};

#[derive(Debug)]
pub struct Checked {
    pub lists: Vec<Listed>,
    pub objects: usize,
    pub bytes: u64,
    pub patches: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Whole,
    Hashes,
}

#[derive(Clone, Copy)]
pub struct Olds<'a> {
    pub lists: &'a [&'a Listed],
    pub folders: &'a [PathBuf],
}

pub fn storage(folder: &Path, olds: Olds<'_>, depth: Depth, memory: u64, jobs: usize) -> Result<Checked> {
    let mut lists = Vec::new();
    let mut found: BTreeMap<String, u64> = BTreeMap::new();
    for entry in std::fs::read_dir(folder).with_context(|| folder.display().to_string())? {
        let path = entry.with_context(|| folder.display().to_string())?.path();
        let name = path.file_name().and_then(|name| name.to_str()).context("a name that is not UTF-8")?.to_owned();
        let Found::File(size) = look(&path)? else { bail!("{name}: not a plain file") };
        if let Some(of) = name.strip_suffix(".json") {
            let listed = Listed::read(bytes(&path, MAX_LIST)?).with_context(|| name.clone())?;
            ensure!(listed.hash.to_string() == of, "{name}: named by another hash than its own");
            lists.push(listed);
        } else {
            found.insert(name, size);
        }
    }
    lists.sort_by_key(|listed| listed.list.platform);
    let platforms: Vec<Platform> = lists.iter().map(|listed| listed.list.platform).collect();
    ensure!(platforms == Platform::ALL, "not one build list for each of the two systems");
    let one = &lists[0].list;
    let same = lists.iter().all(|l| (l.list.id, &l.list.commit, l.list.created) == (one.id, &one.commit, one.created));
    ensure!(same, "the two systems' lists are of different builds");
    let refused: Vec<String> = lists.iter().flat_map(duties::of_a_list).collect();
    ensure!(refused.is_empty(), "{}", refused.join("\n"));

    let named: BTreeMap<String, &Object> = objects(&lists).map(|object| (object.name(), object)).collect();
    for (name, size) in &found {
        ensure!(named.contains_key(name), "{name}: no build list names it");
        ensure!(named[name].size == *size, "{name}: {size} bytes, and the list says {}", named[name].size);
    }
    let missing: Vec<&String> = named.keys().filter(|name| !found.contains_key(*name)).collect();
    ensure!(missing.is_empty(), "missing: {missing:?}");
    let assets = found.len() + lists.len();
    ensure!(assets <= MAX_OBJECTS, "{assets} files: more than {MAX_OBJECTS}");

    let mut work = Vec::new();
    for (name, object) in &named {
        work.push(Job::new(4 << 20, move || {
            ensure!(hash(&folder.join(name))? == Some(object.hash), "{name}: other bytes than its name says");
            Ok(())
        }));
    }
    let published: BTreeMap<Hash, &ssx_update::list::File> =
        olds.lists.iter().flat_map(|listed| &listed.list.files).map(|file| (file.hash, file)).collect();
    let (mut patches, mut done) = (0, BTreeSet::new());
    for file in lists.iter().flat_map(|listed| &listed.list.files) {
        if done.insert((file.hash, file.hash)) && depth == Depth::Whole {
            work.push(Job::new(160 << 20, move || {
                let object = BufReader::new(File::open(folder.join(file.whole.name()))?);
                ssx_update::zstd::unpack(object, &mut io::sink(), file.size, &file.hash, || false)
                    .with_context(|| format!("{}: {}", file.path, file.whole.name()))
            }));
        }
        for patch in &file.patches {
            let name = patch.object.name();
            let saves = patch.object.size * 100 <= file.whole.size * MOST_PERCENT;
            ensure!(saves, "{}: {name} saves less than {} %", file.path, 100 - MOST_PERCENT);
            if !done.insert((patch.from, file.hash)) {
                continue;
            }
            patches += 1;
            let old = published.get(&patch.from);
            let old = *old.with_context(|| format!("{}: {name} is for a file of no published build", file.path))?;
            if depth == Depth::Whole {
                work.push(Job::new(old.size + (32 << 20), move || {
                    apply(&folder.join(patch.object.name()), patch, old, olds.folders, file)
                        .with_context(|| format!("{}: {}", file.path, patch.object.name()))
                }));
            }
        }
    }
    run(work, memory, jobs)?;
    Ok(Checked { objects: found.len(), bytes: found.values().sum(), patches, lists })
}

fn apply(
    at: &Path,
    patch: &ssx_update::list::Patch,
    old: &ssx_update::list::File,
    folders: &[PathBuf],
    file: &ssx_update::list::File,
) -> Result<()> {
    let before = unpacked(folders, &old.whole, old.size, &old.hash)?;
    let patching = Patching {
        old: Cursor::new(&before),
        old_size: old.size,
        patch: &|| File::open(at),
        patch_size: patch.object.size,
        size: file.size,
        hash: &file.hash,
        limit: patch::LIMIT,
        stop: &|| false,
    };
    Ok(patch::apply(patching, &mut io::sink())?)
}

pub fn objects(lists: &[Listed]) -> impl Iterator<Item = &Object> {
    let files = lists.iter().flat_map(|listed| &listed.list.files);
    files.flat_map(|file| [&file.whole].into_iter().chain(file.patches.iter().map(|patch| &patch.object)))
}
