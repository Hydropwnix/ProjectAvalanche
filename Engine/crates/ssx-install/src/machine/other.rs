use std::io;
use std::path::{Path, PathBuf};

use super::{Drive, FileSystem, Personal, Volume};

pub fn drive(_: &Path) -> Drive {
    Drive::Fixed
}

pub fn volume(dir: &Path) -> io::Result<Volume> {
    let free = ssx_files::free_space(dir)?;
    Ok(Volume { drive: Drive::Fixed, kind: FileSystem::Other, free, starts_programs: true, keeps_rights: true })
}

pub fn same_volume(_: &Path, _: &Path) -> io::Result<bool> {
    Ok(false)
}

pub fn system_folders() -> Vec<PathBuf> {
    ["/usr", "/bin", "/sbin", "/etc", "/System", "/Library"].map(PathBuf::from).into()
}

pub fn personal_folders() -> Vec<(Personal, PathBuf)> {
    Vec::new()
}

pub fn synced(_: &Path) -> bool {
    false
}

pub fn link_handler_folder() -> Option<PathBuf> {
    None
}

pub fn player_folder() -> Option<PathBuf> {
    None
}
