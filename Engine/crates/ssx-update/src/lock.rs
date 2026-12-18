use std::fs::{File, OpenOptions, TryLockError};
use std::io;

use crate::disk::{Folder, Found, look, named};
use crate::error::Error;

#[derive(Debug)]
pub struct Lock {
    _file: File,
}

impl Lock {
    pub fn take(folder: &Folder) -> Result<Self, Error> {
        match look(&folder.update())? {
            Found::Nothing => ssx_files::create_dir_all(&folder.update()).map_err(io::Error::from)?,
            Found::Folder => {}
            Found::File(_) | Found::Other => return Err(Error::Blocked(folder.update())),
        }
        let path = folder.lock();
        if !matches!(look(&path)?, Found::Nothing | Found::File(_)) {
            return Err(Error::Blocked(path));
        }
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path);
        let file = file.map_err(|e| named(&path, e))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(Error::Busy),
            Err(TryLockError::Error(e)) => Err(named(&path, e).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::disk::Scratch;
    use crate::types::Platform;

    #[test]
    fn one_launcher_at_a_time() {
        let scratch = Scratch::new("lock");
        let folder = Folder::new(scratch.path(), Platform::LinuxX64);
        let first = Lock::take(&folder).unwrap();
        assert!(matches!(Lock::take(&folder), Err(Error::Busy)));
        drop(first);
        assert!(folder.lock().is_file(), "the file alone is no lock");
        drop(Lock::take(&folder).unwrap());
        std::fs::remove_dir_all(folder.update()).unwrap();
        std::fs::write(folder.update(), b"").unwrap();
        assert!(matches!(Lock::take(&folder), Err(Error::Blocked(_))));
    }
}
