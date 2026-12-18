#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;
#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(not(any(windows, target_os = "linux")))]
use other as sys;

use std::io;
use std::path::{Path, PathBuf};

use ssx_update::disk::Files;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    Fixed,
    Removable,
    Network,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub drive: Drive,
    pub kind: FileSystem,
    pub free: u64,
    pub starts_programs: bool,
    pub keeps_rights: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSystem {
    Fat32,
    ExFat,
    Other,
}

pub const FAT32_FILE: u64 = u32::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Personal {
    Desktop,
    Documents,
}

pub trait Machine {
    fn drive(&self, path: &Path) -> Drive;

    fn volume(&self, dir: &Path) -> io::Result<Volume>;

    fn system_folders(&self) -> Vec<PathBuf>;

    fn personal_folders(&self) -> Vec<(Personal, PathBuf)>;

    fn synced(&self, dir: &Path) -> bool;

    fn files(&self) -> &dyn Files {
        &ssx_update::disk::Real
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Real;

impl Machine for Real {
    fn drive(&self, path: &Path) -> Drive {
        sys::drive(path)
    }

    fn volume(&self, dir: &Path) -> io::Result<Volume> {
        sys::volume(dir)
    }

    fn system_folders(&self) -> Vec<PathBuf> {
        sys::system_folders().into_iter().filter_map(resolved).collect()
    }

    fn personal_folders(&self) -> Vec<(Personal, PathBuf)> {
        sys::personal_folders().into_iter().filter_map(|(what, dir)| Some((what, resolved(dir)?))).collect()
    }

    fn synced(&self, dir: &Path) -> bool {
        sys::synced(dir)
    }
}

fn resolved(dir: PathBuf) -> Option<PathBuf> {
    crate::place::resolve(&dir).ok()
}

pub fn same_volume(a: &Path, b: &Path) -> io::Result<bool> {
    sys::same_volume(a, b)
}

#[cfg(windows)]
pub fn listed(key: &str) -> Option<crate::listed::Listed> {
    sys::listed(key)
}

#[cfg(windows)]
pub fn set_listed(key: &str, version: &str, kilobytes: u32) -> io::Result<()> {
    sys::set_listed(key, version, kilobytes)
}

pub fn link_handler_folder() -> Option<PathBuf> {
    sys::link_handler_folder()
}

pub fn player_folder() -> Option<PathBuf> {
    sys::player_folder()
}
