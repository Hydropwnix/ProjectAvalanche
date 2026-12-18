use std::ffi::OsString;
use std::io;
use std::path::Path;

use ssx_core::layout::{APP_FOLDER, LAUNCHER};
use ssx_update::disk::{Found, look};

pub const APP_ID: &str = "{BC088E2C-8A58-44C6-8DE1-2B556609C9E0}";

pub const UNINSTALLER: [&str; 3] = ["unins000.exe", "unins000.dat", "unins000.msg"];

pub fn key() -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_ID}_is1")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub folder: OsString,
    pub version: Option<OsString>,
    pub kilobytes: Option<u32>,
}

pub fn program_bytes(root: &Path) -> u64 {
    fn below(path: &Path) -> u64 {
        match look(path) {
            Ok(Found::File(size)) => size,
            Ok(Found::Folder) => {
                std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| below(&e.path())).sum()
            }
            _ => 0,
        }
    }
    [LAUNCHER, APP_FOLDER].iter().chain(&UNINSTALLER).map(|name| below(&root.join(name))).sum()
}

pub fn same_folder(listed: &str, root: &Path) -> bool {
    let plain = |text: &str| text.trim_end_matches(['\\', '/']).to_lowercase();
    root.to_str().is_some_and(|root| !listed.is_empty() && plain(listed) == plain(root))
}

pub fn is_listed(key: &str, root: &Path) -> bool {
    #[cfg(windows)]
    {
        crate::machine::listed(key).is_some_and(|entry| same_folder(&entry.folder.to_string_lossy(), root))
    }
    #[cfg(not(windows))]
    {
        let _ = (key, root);
        false
    }
}

// PORT(choice): the launcher keeps only the entry Setup made for this very folder (`InstallLocation`), never makes one
// and never touches another folder's, because the updater changes the program after Setup wrote the version and the
// size. Windows' "Installed apps"; the console had its own dashboard.
pub fn bring_up_to_date(key: &str, root: &Path, version: &str, bytes: u64) -> io::Result<bool> {
    #[cfg(windows)]
    {
        let Some(entry) = crate::machine::listed(key) else { return Ok(false) };
        if !same_folder(&entry.folder.to_string_lossy(), root) {
            return Ok(false);
        }
        let kilobytes = u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX);
        if entry.version.as_deref() != Some(std::ffi::OsStr::new(version)) || entry.kilobytes != Some(kilobytes) {
            crate::machine::set_listed(key, version, kilobytes)?;
        }
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let _ = (key, root, version, bytes);
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
