use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ssx_files::newer::Syntax;

use super::list::{Entry, List};
use super::migrate::{self, Migrated};
use super::newer;
use super::{
    FORMAT, IN_USE_FILE, LIST_FILE, LOCK_FILE, MAX_LIST_BYTES, MAX_PROFILES, PROFILES_DIR, ProfileError, ProfileId,
    SAVE_FILE,
};

// PORT(choice): 10 s, looked at every 10 ms, as `ssx_files::update`'s wait (an operation takes milliseconds; the
// migration copies a few MB); the console's profiles were the dashboard's.
const LOCK_WAIT: Duration = Duration::from_secs(10);
const LOCK_POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Debug)]
pub struct Store {
    app: PathBuf,
    wait: Duration,
}

#[derive(Debug)]
pub struct Opened {
    pub list: List,
    pub migrated: Option<Migrated>,
}

#[derive(Debug)]
pub struct Lease {
    pub id: ProfileId,
    pub name: Option<String>,
    pub save: PathBuf,
    store: Store,
    _lock: File,
}

#[derive(Debug)]
pub struct Held {
    _lock: Locked,
    profiles: Vec<File>,
}

impl Held {
    pub(crate) fn let_folders_go(&mut self) {
        self.profiles.clear();
    }
}

#[derive(Debug)]
pub(crate) struct Locked {
    _file: File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Missing,
    Folder,
    File,
    Other,
}

pub(crate) fn kind(path: &Path) -> Result<Kind, ProfileError> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Ok(Kind::Other),
        Ok(m) if m.is_dir() => Ok(Kind::Folder),
        Ok(m) if m.is_file() => Ok(Kind::File),
        Ok(_) => Ok(Kind::Other),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kind::Missing),
        Err(e) => Err(io(path, &e)),
    }
}

pub(crate) fn io(path: &Path, e: &std::io::Error) -> ProfileError {
    ProfileError::Io(format!(
        "{}: {}",
        ssx_core::text::shown_max(&path.to_string_lossy(), ssx_core::text::PATH_CHARS),
        ssx_core::text::message(&e.to_string())
    ))
}

fn try_lock_at(path: &Path) -> Result<Option<File>, ProfileError> {
    if kind(path)? == Kind::Missing {
        match ssx_files::create(path, b"", &ssx_files::Options::new()) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    let file = match ssx_files::open_plain(path)? {
        Some(f) => f,
        None => return Err(ProfileError::Foreign(path.to_path_buf(), "a lock file")),
    };
    match ssx_files::try_lock_writers(&file) {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(io(path, &e)),
    }
}

impl Store {
    pub fn new(app_dir: impl Into<PathBuf>) -> Self {
        Store { app: app_dir.into(), wait: LOCK_WAIT }
    }

    #[cfg(test)]
    pub(crate) fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    pub fn app_dir(&self) -> &Path {
        &self.app
    }

    pub fn dir(&self) -> PathBuf {
        self.app.join(PROFILES_DIR)
    }

    pub fn list_path(&self) -> PathBuf {
        self.dir().join(LIST_FILE)
    }

    pub fn profile_dir(&self, id: &ProfileId) -> PathBuf {
        self.dir().join(id.as_str())
    }

    pub fn save_path(&self, id: &ProfileId) -> PathBuf {
        self.profile_dir(id).join(SAVE_FILE)
    }

    pub(crate) fn lock(&self) -> Result<Locked, ProfileError> {
        ssx_files::create_dir_all(&self.app)?;
        let path = self.app.join(LOCK_FILE);
        let deadline = Instant::now() + self.wait;
        loop {
            if let Some(f) = try_lock_at(&path)? {
                return Ok(Locked { _file: f });
            }
            if Instant::now() >= deadline {
                return Err(ProfileError::Busy);
            }
            std::thread::sleep(LOCK_POLL);
        }
    }

    pub fn read(&self) -> Result<Option<List>, ProfileError> {
        match kind(&self.dir())? {
            Kind::Missing => return Ok(None),
            Kind::Folder => {}
            _ => return Err(ProfileError::Foreign(self.dir(), "a folder")),
        }
        let path = self.list_path();
        let file = match ssx_files::open_plain(&path) {
            Ok(Some(f)) => f,
            Ok(None) => {
                return Err(ProfileError::List(format!("{LIST_FILE} is not a plain file (a link or a folder)")));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(ProfileError::NoList),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_LIST_BYTES + 1).read_to_end(&mut bytes).map_err(|e| io(&path, &e))?;
        Syntax::Toml.check(&bytes, FORMAT).map_err(|newer| ProfileError::Newer(path, newer))?;
        List::parse(&bytes, LIST_FILE).map(Some).map_err(ProfileError::List)
    }

    fn read_locked(&self, _lock: &Locked) -> Result<List, ProfileError> {
        self.read()?.ok_or(ProfileError::NoList)
    }

    fn write(&self, _lock: &Locked, list: &List) -> Result<(), ProfileError> {
        let bytes = list.to_checked_bytes().map_err(ProfileError::Unwritable)?;
        ssx_files::replace(&self.list_path(), &bytes, &ssx_files::Options::new())?;
        Ok(())
    }

    pub fn open(&self) -> Result<Opened, ProfileError> {
        let lock = self.lock()?;
        let migrated = match self.read()? {
            Some(list) => return Ok(Opened { list, migrated: None }),
            None => migrate::migrate(self, &lock)?,
        };
        let list = self.read_locked(&lock)?;
        Ok(Opened { list, migrated: Some(migrated) })
    }

    pub fn create(&self, raw: &str) -> Result<(List, ProfileId), ProfileError> {
        let name = ssx_core::name::player_name(raw).map_err(ProfileError::Name)?;
        let lock = self.lock()?;
        let mut list = self.read_locked(&lock)?;
        if list.profiles.len() >= MAX_PROFILES {
            return Err(ProfileError::Full);
        }
        if let Some(other) = list.named_like(&name, None).and_then(|e| e.name.clone()) {
            return Err(ProfileError::NameTaken(other));
        }
        let taken =
            |id: &ProfileId| list.get(id).is_some() || !matches!(kind(&self.profile_dir(id)), Ok(Kind::Missing));
        let id = ProfileId::generate(taken).ok_or_else(|| ProfileError::Io("no free profile id".into()))?;
        list.profiles.push(Entry::new(id.clone(), Some(name)));
        list.active = id.clone();
        self.write(&lock, &list)?;
        Ok((list, id))
    }

    pub fn rename(&self, id: &ProfileId, raw: &str) -> Result<List, ProfileError> {
        let name = ssx_core::name::player_name(raw).map_err(ProfileError::Name)?;
        let lock = self.lock()?;
        let list = self.read_locked(&lock)?;
        if list.get(id).is_none() {
            return Err(ProfileError::NotFound(id.clone()));
        }
        let _held = self.hold_existing(&lock, id)?;
        self.renamed(&lock, list, id, name)
    }

    fn renamed(&self, lock: &Locked, mut list: List, id: &ProfileId, name: String) -> Result<List, ProfileError> {
        if let Some(other) = list.named_like(&name, Some(id)).and_then(|e| e.name.clone()) {
            return Err(ProfileError::NameTaken(other));
        }
        let entry = list.profiles.iter_mut().find(|e| &e.id == id).ok_or_else(|| ProfileError::NotFound(id.clone()))?;
        entry.name = Some(name);
        self.write(lock, &list)?;
        Ok(list)
    }

    pub fn set_active(&self, id: &ProfileId) -> Result<List, ProfileError> {
        let lock = self.lock()?;
        let mut list = self.read_locked(&lock)?;
        if list.get(id).is_none() {
            return Err(ProfileError::NotFound(id.clone()));
        }
        list.active = id.clone();
        self.write(&lock, &list)?;
        Ok(list)
    }

    pub fn delete(
        &self,
        id: &ProfileId,
        remove: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<List, ProfileError> {
        let lock = self.lock()?;
        let mut list = self.read_locked(&lock)?;
        let at = list.profiles.iter().position(|e| &e.id == id).ok_or_else(|| ProfileError::NotFound(id.clone()))?;
        if list.profiles.len() == 1 {
            return Err(ProfileError::LastProfile);
        }
        if self.hold_existing(&lock, id)?.is_some() {
            remove(&self.profile_dir(id)).map_err(ProfileError::Io)?;
        }
        list.profiles.remove(at);
        if &list.active == id {
            let next = list.profiles.get(at).or(list.profiles.last()).map(|e| e.id.clone());
            list.active = next.ok_or(ProfileError::LastProfile)?;
        }
        self.write(&lock, &list)?;
        Ok(list)
    }

    pub fn in_use(&self, id: &ProfileId) -> Result<bool, ProfileError> {
        let lock = self.lock()?;
        self.probe(&lock, id)
    }

    pub fn hold_still(&self) -> Result<Held, ProfileError> {
        let lock = self.lock()?;
        let dir = self.dir();
        let mut profiles = Vec::new();
        match kind(&dir)? {
            Kind::Missing => {}
            Kind::Folder => {
                for entry in std::fs::read_dir(&dir).map_err(|e| io(&dir, &e))? {
                    let entry = entry.map_err(|e| io(&dir, &e))?;
                    let Some(id) = entry.file_name().to_str().and_then(ProfileId::parse) else { continue };
                    if let Some(file) = self.hold_existing(&lock, &id)? {
                        profiles.push(file);
                    }
                }
            }
            _ => return Err(ProfileError::Foreign(dir, "a folder")),
        }
        Ok(Held { _lock: lock, profiles })
    }

    pub fn read_playing(&self) -> Result<(List, Vec<ProfileId>), ProfileError> {
        let lock = self.lock()?;
        let list = self.read_locked(&lock)?;
        let playing = list.profiles.iter().filter(|e| matches!(self.probe(&lock, &e.id), Ok(true)));
        let playing = playing.map(|e| e.id.clone()).collect();
        Ok((list, playing))
    }

    pub fn with_profile<T>(
        &self,
        id: &ProfileId,
        f: impl FnOnce(&Path) -> Result<T, ProfileError>,
    ) -> Result<Option<T>, ProfileError> {
        let lock = self.lock()?;
        let list = self.read_locked(&lock)?;
        if list.get(id).is_none() {
            return Err(ProfileError::NotFound(id.clone()));
        }
        let Some(_held) = self.hold_existing(&lock, id)? else { return Ok(None) };
        let save = self.save_path(id);
        newer::check(&save)?;
        f(&save).map(Some)
    }

    pub fn with_every_profile<T>(
        &self,
        f: impl FnOnce(&[(ProfileId, PathBuf)]) -> Result<T, ProfileError>,
    ) -> Result<T, ProfileError> {
        let lock = self.lock()?;
        let list = self.read_locked(&lock)?;
        let mut held = Vec::new();
        let mut saves = Vec::new();
        for e in &list.profiles {
            if let Some(file) = self.hold_existing(&lock, &e.id)? {
                held.push(file);
                let save = self.save_path(&e.id);
                newer::check(&save)?;
                saves.push((e.id.clone(), save));
            }
        }
        f(&saves)
    }

    fn probe(&self, _lock: &Locked, id: &ProfileId) -> Result<bool, ProfileError> {
        let path = self.profile_dir(id).join(IN_USE_FILE);
        match kind(&path)? {
            Kind::Missing => return Ok(false),
            Kind::File => {}
            _ => return Err(ProfileError::Foreign(path, "a lock file")),
        }
        let Some(file) = ssx_files::open_plain(&path)? else { return Err(ProfileError::Foreign(path, "a lock file")) };
        match ssx_files::try_lock_writers(&file) {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(e)) => Err(io(&path, &e)),
        }
    }

    fn hold_existing(&self, _lock: &Locked, id: &ProfileId) -> Result<Option<File>, ProfileError> {
        let dir = self.profile_dir(id);
        match kind(&dir)? {
            Kind::Missing => Ok(None),
            Kind::Folder => {
                try_lock_at(&dir.join(IN_USE_FILE))?.ok_or_else(|| ProfileError::InUse(id.clone())).map(Some)
            }
            _ => Err(ProfileError::Foreign(dir, "a profile folder")),
        }
    }

    fn hold(&self, _lock: &Locked, list: &List, id: &ProfileId) -> Result<File, ProfileError> {
        if list.get(id).is_none() {
            return Err(ProfileError::NotFound(id.clone()));
        }
        let dir = self.profile_dir(id);
        match kind(&dir)? {
            Kind::Missing => ssx_files::create_dir_all(&dir)?,
            Kind::Folder => {}
            _ => return Err(ProfileError::Foreign(dir, "a profile folder")),
        }
        try_lock_at(&dir.join(IN_USE_FILE))?.ok_or_else(|| ProfileError::InUse(id.clone()))
    }

    pub fn lease(&self, id: Option<&ProfileId>) -> Result<(Lease, Option<Migrated>), ProfileError> {
        let lock = self.lock()?;
        let (list, migrated) = match (self.read()?, id) {
            (Some(list), _) => (list, None),
            (None, None) => {
                let m = migrate::migrate(self, &lock)?;
                (self.read_locked(&lock)?, Some(m))
            }
            (None, Some(id)) => return Err(ProfileError::NotFound(id.clone())),
        };
        let id = id.unwrap_or(&list.active).clone();
        let file = self.hold(&lock, &list, &id)?;
        let name = list.get(&id).and_then(|e| e.name.clone());
        let save = self.save_path(&id);
        newer::check(&save)?;
        Ok((Lease { id, name, save, store: self.clone(), _lock: file }, migrated))
    }

    pub fn repair(&self) -> Result<super::Repaired, ProfileError> {
        let lock = self.lock()?;
        migrate::repair(self, &lock)
    }
}

impl Lease {
    pub fn rename(&mut self, raw: &str) -> Result<String, ProfileError> {
        let name = ssx_core::name::player_name(raw).map_err(ProfileError::Name)?;
        let lock = self.store.lock()?;
        let list = self.store.read_locked(&lock)?;
        self.store.renamed(&lock, list, &self.id, name.clone())?;
        self.name = Some(name.clone());
        Ok(name)
    }

    pub fn dir(&self) -> PathBuf {
        self.store.profile_dir(&self.id)
    }
}
