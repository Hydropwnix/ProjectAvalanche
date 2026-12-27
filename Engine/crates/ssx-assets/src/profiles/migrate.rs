use std::path::{Path, PathBuf};

use super::list::{Entry, List};
use super::store::{Kind, Locked, Store, io, kind};
use super::{LIST_FILE, MAX_PROFILES, OLD_SAVES_DIR, PROFILE_FILES, ProfileError, ProfileId};

pub const STAGING: &str = "Profiles.new";
const MAX_ASIDE: u32 = 99;

#[derive(Clone, Debug, PartialEq)]
pub struct Migrated {
    pub id: ProfileId,
    pub name: Option<String>,
    pub copied: Vec<&'static str>,
    pub name_note: Option<String>,
}

#[derive(Debug)]
pub struct Repaired {
    pub list: List,
    pub kept: Option<PathBuf>,
    pub adopted: usize,
    pub left_out: usize,
    pub migrated: Option<Migrated>,
}

fn old_files(app: &Path) -> Result<Vec<(&'static str, PathBuf)>, ProfileError> {
    let old = app.join(OLD_SAVES_DIR);
    match kind(&old)? {
        Kind::Missing => return Ok(Vec::new()),
        Kind::Folder => {}
        _ => return Err(ProfileError::Foreign(old, "a folder")),
    }
    let mut files = Vec::new();
    for name in PROFILE_FILES {
        let path = old.join(name);
        match kind(&path)? {
            Kind::Missing => {}
            Kind::File => files.push((name, path)),
            _ => return Err(ProfileError::Foreign(path, "a plain file")),
        }
    }
    Ok(files)
}

fn settings_name(app: &Path) -> (Option<String>, Option<String>) {
    let path = app.join("settings.json");
    let members = match ssx_config::settings_file::read_object(&path) {
        Ok(m) => m,
        Err(e) => return (None, Some(format!("settings.json cannot be read: {e:#}"))),
    };
    match members.get("player_name") {
        None => (None, None),
        Some(serde_json::Value::String(s)) => match ssx_core::name::player_name(s) {
            Ok(n) if &n == s => (Some(n), None),
            Ok(_) => (None, Some("settings.json's `player_name` is not written as the rule writes it".into())),
            Err(r) => (None, Some(format!("settings.json's `player_name`: {r}"))),
        },
        Some(_) => (None, Some("settings.json's `player_name` is not a text".into())),
    }
}

fn remove_any(path: &Path) -> Result<(), ProfileError> {
    let done = match kind(path)? {
        Kind::Missing => Ok(()),
        Kind::Folder => std::fs::remove_dir_all(path),
        Kind::File | Kind::Other => std::fs::remove_file(path),
    };
    done.map_err(|e| io(path, &e))
}

fn stage(store: &Store) -> Result<(PathBuf, Migrated, List), ProfileError> {
    let app = store.app_dir();
    let staging = app.join(STAGING);
    remove_any(&staging)?;
    let files = old_files(app)?;
    let (name, name_note) = settings_name(app);
    let id = ProfileId::generate(|_| false).ok_or_else(|| ProfileError::Io("no free profile id".into()))?;
    let made = (|| {
        ssx_files::create_dir_all(&staging)?;
        if !files.is_empty() {
            let dir = staging.join(id.as_str());
            ssx_files::create_dir_all(&dir)?;
            for (file, from) in &files {
                ssx_files::copy_new(from, &dir.join(file))?;
            }
        }
        let list = List::single(Entry::new(id.clone(), name.clone()));
        let bytes = list.to_checked_bytes().map_err(ProfileError::Unwritable)?;
        ssx_files::create(&staging.join(LIST_FILE), &bytes, &ssx_files::Options::new())?;
        Ok::<_, ProfileError>(list)
    })();
    match made {
        Ok(list) => {
            let copied = files.iter().map(|(f, _)| *f).collect();
            Ok((staging, Migrated { id, name, copied, name_note }, list))
        }
        Err(e) => {
            let _ = remove_any(&staging);
            Err(e)
        }
    }
}

pub(crate) fn migrate(store: &Store, _lock: &Locked) -> Result<Migrated, ProfileError> {
    let (staging, migrated, _) = stage(store)?;
    if let Err(e) = ssx_files::install_folder(&staging, &store.dir()) {
        let _ = remove_any(&staging);
        return Err(e.into());
    }
    Ok(migrated)
}

fn id_folders(store: &Store) -> Result<Vec<ProfileId>, ProfileError> {
    let dir = store.dir();
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| io(&dir, &e))? {
        let entry = entry.map_err(|e| io(&dir, &e))?;
        let Some(id) = entry.file_name().to_str().and_then(ProfileId::parse) else { continue };
        if kind(&entry.path())? == Kind::Folder {
            ids.push(id);
        }
    }
    ids.sort();
    Ok(ids)
}

pub(crate) fn repair(store: &Store, lock: &Locked) -> Result<Repaired, ProfileError> {
    match store.read() {
        Ok(Some(list)) => return Ok(Repaired { list, kept: None, adopted: 0, left_out: 0, migrated: None }),
        Ok(None) => {
            let migrated = migrate(store, lock)?;
            let list = store.read()?.ok_or(ProfileError::NoList)?;
            return Ok(Repaired { list, kept: None, adopted: 0, left_out: 0, migrated: Some(migrated) });
        }
        Err(ProfileError::List(_) | ProfileError::NoList) => {}
        Err(e) => return Err(e),
    }
    let path = store.list_path();
    let kept = match kind(&path)? {
        Kind::Missing => None,
        _ => {
            let names = (1..=MAX_ASIDE).map(|n| store.dir().join(format!("{LIST_FILE}.unread{n}")));
            let aside = ssx_files::move_aside(&path, names)?;
            Some(aside.ok_or_else(|| ProfileError::Io(format!("{MAX_ASIDE} unreadable lists are kept already")))?)
        }
    };
    let mut ids = id_folders(store)?;
    let left_out = ids.len().saturating_sub(MAX_PROFILES);
    ids.truncate(MAX_PROFILES);
    let (list, migrated) = match ids.first() {
        Some(first) => {
            let mut list = List::single(Entry::new(first.clone(), None));
            list.profiles.extend(ids[1..].iter().map(|id| Entry::new(id.clone(), None)));
            (list, None)
        }
        None => {
            let (staging, migrated, list) = stage(store)?;
            let folder = staging.join(migrated.id.as_str());
            let moved = match kind(&folder) {
                Ok(Kind::Folder) => ssx_files::sync_tree(&staging)
                    .and_then(|()| ssx_files::rename_new(&folder, &store.profile_dir(&migrated.id)))
                    .map_err(ProfileError::from),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            };
            let _ = remove_any(&staging);
            moved?;
            (list, Some(migrated))
        }
    };
    let bytes = list.to_checked_bytes().map_err(ProfileError::Unwritable)?;
    ssx_files::replace(&path, &bytes, &ssx_files::Options::new())?;
    let adopted = if migrated.is_some() { 0 } else { list.profiles.len() };
    Ok(Repaired { list, kept, adopted, left_out, migrated })
}
