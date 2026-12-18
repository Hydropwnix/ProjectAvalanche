use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use crate::disk::{Folder, Found, hash, look, may_run, named, plain_folders};
use crate::error::Error;
use crate::journal::{Keep, Moves};
use crate::list::{BuildList, File, MAX_BUILD, Object, Part, Patch};
use crate::patch;
use crate::path::{FilePath, below, flat};
use crate::types::Hash;

#[derive(Clone, Copy)]
pub struct Builds<'a> {
    pub folder: &'a Folder,
    pub new: &'a BuildList,
    pub old: Option<&'a BuildList>,
    pub kept: Option<(&'a BuildList, &'a Path)>,
    pub other: Option<&'a Folder>,
    pub wanted: &'a dyn Fn(&Part) -> bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    Here(PathBuf),
    Get(Object),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patched {
    pub object: Object,
    pub old: PathBuf,
    pub from: Hash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comes {
    pub file: File,
    pub from: From,
    pub patch: Option<Patched>,
}

impl Comes {
    pub fn object(&self) -> Option<&Object> {
        match (&self.from, &self.patch) {
            (From::Here(_), _) => None,
            (From::Get(_), Some(patch)) => Some(&patch.object),
            (From::Get(whole), None) => Some(whole),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub keep: Keep,
    pub build: u16,
    pub comes: Vec<Comes>,
    pub launcher: Option<(Comes, Hash)>,
    pub leaves: Vec<Moves>,
    pub others: Vec<FilePath>,
    pub stays: usize,
}

impl Plan {
    pub fn nothing(&self) -> bool {
        self.comes.is_empty() && self.launcher.is_none() && self.leaves.is_empty()
    }

    pub fn all(&self) -> impl Iterator<Item = &Comes> {
        self.comes.iter().chain(self.launcher.as_ref().map(|(launcher, _)| launcher))
    }

    pub fn objects(&self) -> Vec<&Object> {
        let mut seen = BTreeSet::new();
        self.all().filter_map(Comes::object).filter(|object| seen.insert(object.hash)).collect()
    }

    pub fn download(&self) -> u64 {
        self.objects().iter().map(|object| object.size).sum()
    }

    // PORT(choice): 64 MB on top and 4 KB a file: the journal, the lists and the backup of the saves are a few MB, and a
    // file system rounds each file up; an update that stops for want of space has cost the player a download. The
    // console installed nothing.
    pub fn space(&self, folder: &Folder) -> u64 {
        const ROUND: u64 = 4096;
        const REST: u64 = 64_000_000;
        let missing = self.objects().into_iter().filter(|object| {
            !matches!(look(&folder.objects().join(object.name())), Ok(Found::File(size)) if size == object.size)
        });
        let objects: u64 = missing.map(|object| object.size + ROUND).sum();
        let files: u64 = self.all().map(|comes| comes.file.size + ROUND).sum();
        let launcher = match look(&folder.launcher()) {
            Ok(Found::File(size)) if self.launcher.is_some() => size,
            _ => 0,
        };
        let instead = self.all().filter(|comes| comes.patch.is_some()).map(|comes| comes.file.whole.size + ROUND);
        objects + files + launcher + instead.max().unwrap_or(0) + REST
    }
}

struct Looked(RefCell<HashMap<PathBuf, Option<Hash>>>);

impl Looked {
    fn hash(&self, path: &Path) -> io::Result<Option<Hash>> {
        if let Some(known) = self.0.borrow().get(path) {
            return Ok(*known);
        }
        let hash = hash(path)?;
        self.0.borrow_mut().insert(path.to_path_buf(), hash);
        Ok(hash)
    }

    fn is(&self, path: &Path, size: u64, hash: &Hash) -> io::Result<bool> {
        Ok(look(path)? == Found::File(size) && self.hash(path)? == Some(*hash))
    }
}

pub fn plan(builds: Builds<'_>) -> Result<Plan, Error> {
    let Builds { folder, new, old, wanted, .. } = builds;
    let looked = Looked(RefCell::default());
    let keep = match old {
        None => Keep::Unlisted,
        Some(old) if old.id == new.id => Keep::Repair,
        Some(old) => Keep::Build(old.id.build),
    };
    let launcher_path = FilePath::launcher(folder.platform());
    let old_files: BTreeMap<String, &File> =
        old.iter().flat_map(|list| &list.files).map(|f| (f.path.key(), f)).collect();
    let is_wanted = |file: &&File| new.part(&file.part).is_some_and(|part| part.required || wanted(part));
    let (mut comes, mut staying) = (Vec::new(), BTreeSet::new());
    for file in new.files.iter().filter(is_wanted).filter(|f| f.path != launcher_path) {
        if let Err(link) = plain_folders(folder.root(), &file.path)? {
            return Err(Error::Blocked(link));
        }
        let place = folder.at(&file.path);
        let same_name = old_files.get(&file.path.key()).is_none_or(|old| old.path == file.path);
        if same_name && looked.is(&place, file.size, &file.hash)? && (!file.program || may_run(&place)) {
            staying.insert(file.path.key());
        } else {
            comes.push(file);
        }
    }
    let mut leaves = leaving(builds, &looked, &staying, &launcher_path)?;
    let others = in_the_way(folder, &looked, &comes, &mut leaves)?;
    let source = |file: &File| source(builds, &looked, file);
    let launcher = new.launcher().ok_or_else(|| Error::Refused("a build without a launcher".into()))?;
    let Some(now) = looked.hash(&folder.launcher())? else {
        return Err(Error::Refused(format!("the launcher's file is not called {launcher_path}")));
    };
    let launcher = if now == launcher.hash { None } else { Some((source(launcher)?, now)) };
    let comes = comes.into_iter().map(source).collect::<Result<_, _>>()?;
    let plan = Plan { keep, build: new.id.build, comes, launcher, leaves, others, stays: staying.len() };
    if plan.download() > MAX_BUILD {
        return Err(Error::Refused("more than 4 GiB to download".into()));
    }
    Ok(plan)
}

fn leaving(
    builds: Builds<'_>,
    looked: &Looked,
    staying: &BTreeSet<String>,
    launcher: &FilePath,
) -> Result<Vec<Moves>, Error> {
    let folder = builds.folder;
    let old: Vec<(FilePath, bool)> = match builds.old {
        Some(old) => old.files.iter().map(|f| (f.path.clone(), f.program)).collect(),
        None => flat(folder.platform()).collect(),
    };
    let mut leaves = Vec::new();
    for (path, program) in old {
        if path == *launcher || staying.contains(&path.key()) {
            continue;
        }
        if let Err(link) = plain_folders(folder.root(), &path)? {
            return Err(Error::Blocked(link));
        }
        let place = folder.at(&path);
        if matches!(look(&place)?, Found::File(_))
            && let Some(hash) = looked.hash(&place)?
        {
            leaves.push(Moves { path, hash, program });
        }
    }
    Ok(leaves)
}

fn in_the_way(
    folder: &Folder,
    looked: &Looked,
    comes: &[&File],
    leaves: &mut Vec<Moves>,
) -> Result<Vec<FilePath>, Error> {
    let mut leaving: BTreeSet<String> = leaves.iter().map(|m| m.path.key()).collect();
    let mut others = Vec::new();
    for file in comes {
        let place = folder.at(&file.path);
        match look(&place)? {
            Found::Folder if empties(&place, file.path.as_str(), &leaving)? => {}
            Found::Folder | Found::Other => return Err(Error::Blocked(place)),
            Found::File(_) | Found::Nothing => {}
        }
        for path in file.path.folders().chain([file.path.as_str()]) {
            let place = below(folder.root(), path);
            if !matches!(look(&place)?, Found::File(_)) || leaving.contains(&path.to_ascii_lowercase()) {
                continue;
            }
            let path = FilePath::parse(path, folder.platform()).map_err(|_| Error::Blocked(place.clone()))?;
            let hash = looked.hash(&place)?.ok_or_else(|| Error::Changed(path.to_string()))?;
            leaving.insert(path.key());
            leaves.push(Moves { path: path.clone(), hash, program: false });
            others.push(path);
        }
    }
    Ok(others)
}

fn empties(place: &Path, path: &str, leaving: &BTreeSet<String>) -> io::Result<bool> {
    for entry in std::fs::read_dir(place).map_err(|e| named(place, e))? {
        let entry = entry.map_err(|e| named(place, e))?;
        let Some(below) = entry.file_name().to_str().map(|name| format!("{path}/{name}")) else { return Ok(false) };
        let empties = match look(&entry.path())? {
            Found::Folder => empties(&entry.path(), &below, leaving)?,
            Found::File(_) => leaving.contains(&below.to_ascii_lowercase()),
            Found::Nothing => true,
            Found::Other => false,
        };
        if !empties {
            return Ok(false);
        }
    }
    Ok(true)
}

fn source(builds: Builds<'_>, looked: &Looked, file: &File) -> Result<Comes, Error> {
    let Builds { folder, old, kept, .. } = builds;
    let listed = |list: &BuildList, root: &Path, hash: &Hash| -> Vec<PathBuf> {
        list.files.iter().filter(|f| f.hash == *hash).map(|f| f.path.under(root)).collect()
    };
    let mut places = vec![folder.at(&file.path)];
    places.extend(old.iter().flat_map(|old| listed(old, folder.root(), &file.hash)));
    places.extend(kept.iter().flat_map(|(list, root)| listed(list, root, &file.hash)));
    let name = file.path.as_str().strip_prefix("app/").unwrap_or_default();
    if old.is_none() {
        places.extend(FilePath::parse_flat(name, folder.platform()).map(|path| folder.at(&path)));
    }
    if let Some(other) = builds.other {
        places.push(other.at(&file.path));
        places.extend(FilePath::parse_flat(name, other.platform()).map(|path| other.at(&path)));
    }
    for place in places {
        if looked.is(&place, file.size, &file.hash)? {
            return Ok(Comes { file: file.clone(), from: From::Here(place), patch: None });
        }
    }
    let have = |hash: &Hash| {
        let installed = old.iter().flat_map(|old| listed(old, folder.root(), hash));
        let kept = kept.iter().flat_map(|(list, root)| listed(list, root, hash));
        let mut whole = installed.chain(kept).filter(|place| matches!(looked.hash(place), Ok(Some(h)) if h == *hash));
        whole.find_map(|place| match look(&place) {
            Ok(Found::File(size)) => Some((place, size)),
            _ => None,
        })
    };
    let failed = |patch: &Patch| look(&folder.failed(&patch.object)).is_ok_and(|found| found != Found::Nothing);
    let patch = patch::usable(file, |patch| if failed(patch) { None } else { Some(have(&patch.from)?.1) });
    let patch = patch.and_then(|p| Some(Patched { object: p.object.clone(), old: have(&p.from)?.0, from: p.from }));
    Ok(Comes { file: file.clone(), from: From::Get(file.whole.clone()), patch })
}

#[cfg(test)]
mod tests;
