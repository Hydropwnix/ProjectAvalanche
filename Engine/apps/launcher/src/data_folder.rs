use std::io;
use std::path::{Path, PathBuf};

use ssx_assets::owned::{NoList, Owned};
use ssx_assets::setup;
use ssx_update::disk::{Files, Patient};

pub fn delete(data: &Path, files: &dyn Files) -> Result<(), String> {
    let disk = Patient::new(files);
    if leftover(data) {
        let lock = data.join(setup::SETUP_LOCK);
        disk.run(|files| files.remove(&lock)).map_err(|e| format!("{}: {e}", lock.display()))?;
        let real = std::fs::canonicalize(data).map_err(|e| format!("{}: {e}", data.display()))?;
        return leave_folder(data, &real, files).map_err(|e| format!("{}: {e}", data.display()));
    }
    let said = |path: &Path, e: &io::Error| format!("{}: {e}", path.display());
    let owned = list(data)?;
    let lock = setup::hold_folder(&owned.folder).map_err(|e| format!("{e:#}"))?;
    let owned = list(&owned.folder)?;
    let marker = owned.folder.join(setup::MARKER);
    let deleting = serde_json::json!({
        "format": setup::MARKER_FORMAT, "complete": false, "finished": {}, ssx_assets::owned::DELETING: true
    });
    disk.run(|files| files.write(&marker, deleting.to_string().as_bytes())).map_err(|e| said(&marker, &e))?;
    let remove = |path: &Path| disk.run(|files| files.remove(path)).map_err(|e| said(path, &e));
    let leave = |path: &Path| disk.run(|files| files.remove_folder(path)).map_err(|e| said(path, &e));
    for file in owned.files.keys() {
        remove(&owned.folder.join(file))?;
    }
    for folder in owned.folders.iter().rev() {
        leave(&owned.folder.join(folder))?;
    }
    drop(lock);
    for name in &owned.records {
        remove(&owned.folder.join(name))?;
    }
    leave_folder(data, &owned.folder, files).map_err(|e| said(data, &e))
}

pub fn leftover(data: &Path) -> bool {
    let empty = |meta: std::fs::Metadata| meta.is_file() && meta.len() == 0;
    let records = ssx_assets::owned::RECORDS.iter().filter(|name| **name != setup::SETUP_LOCK);
    let lock = match std::fs::symlink_metadata(data.join(setup::SETUP_LOCK)) {
        Ok(meta) => empty(meta),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    };
    std::fs::symlink_metadata(data).is_ok_and(|meta| meta.is_dir())
        && lock
        && !records.into_iter().any(|name| std::fs::symlink_metadata(data.join(name)).is_ok())
}

fn list(data: &Path) -> Result<Owned, String> {
    Owned::of(data).map_err(|why| match why {
        NoList::Missing => "there is no such folder".to_owned(),
        NoList::NotOurs => "the setup's marker is not in it".to_owned(),
        NoList::Unreadable(why) => format!("the list of its files cannot be used ({why})"),
    })
}

pub fn leave_folder(named: &Path, real: &Path, files: &dyn Files) -> io::Result<()> {
    let disk = Patient::new(files);
    let is_link = |meta: std::fs::Metadata| meta.file_type().is_symlink();
    if disk.run(|files| files.remove_folder(real))? && std::fs::symlink_metadata(named).is_ok_and(is_link) {
        disk.run(|files| files.remove(named))?;
    }
    Ok(())
}

pub fn of_app(app: &Path) -> Vec<Found> {
    let copy = ssx_assets::app_folder::dev::of(app);
    let mut found: Vec<Found> = Vec::new();
    for app in [app, &copy] {
        let named = setup::data_dir_of(app);
        let folder = std::fs::canonicalize(&named).unwrap_or_else(|_| named.clone());
        if found.iter().any(|other| other.folder == folder) {
            continue;
        }
        let bytes = match Owned::of(&named) {
            Ok(owned) => owned.bytes(),
            Err(NoList::Unreadable(_)) => bytes_below(&folder),
            Err(NoList::Missing | NoList::NotOurs) => continue,
        };
        found.push(Found { named, folder, bytes });
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub named: PathBuf,
    pub folder: PathBuf,
    pub bytes: u64,
}

pub fn bytes_below(path: &Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta.len(),
        Ok(meta) if meta.is_dir() => {
            std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| bytes_below(&entry.path())).sum()
        }
        _ => 0,
    }
}

pub mod moving;

#[cfg(test)]
pub(crate) mod tests;
