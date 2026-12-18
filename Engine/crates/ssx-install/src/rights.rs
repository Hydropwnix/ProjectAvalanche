use std::io;
use std::path::Path;

pub fn own(folder: &Path) -> io::Result<bool> {
    #[cfg(windows)]
    return windows::own(folder);
    #[cfg(not(windows))]
    {
        let _ = folder;
        Ok(false)
    }
}

#[cfg(windows)]
#[path = "rights_windows.rs"]
mod windows;
