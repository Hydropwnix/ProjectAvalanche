use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::time::{Duration, Instant};

use crate::disk::{Folder, Found, look, named};
use crate::error::Error;

// PORT(choice): one second, asked every 5 ms. Measured on Linux on 2026-12-18 with 12 threads starting programs: a lock
// let go of stayed taken 0.07 ms in the median and 2.6 ms at the longest; a launcher that works in the folder holds it
// for the whole change, so it is still told, a second later. Windows hands a child no handle the launcher opened (the
// standard library opens none inheritable). The console had no folder a second program could change.
const SETTLE: Duration = Duration::from_secs(1);
const ASKED_EVERY: Duration = Duration::from_millis(5);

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
        let began = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { _file: file }),
                Err(TryLockError::WouldBlock) if began.elapsed() < SETTLE => std::thread::sleep(ASKED_EVERY),
                Err(TryLockError::WouldBlock) => return Err(Error::Busy),
                Err(TryLockError::Error(e)) => return Err(named(&path, e).into()),
            }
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

    #[test]
    fn a_lock_let_go_of_is_free_while_programs_start() {
        use std::process::{Command, Stdio};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        let scratch = Scratch::new("lock-children");
        let folder = Folder::new(scratch.path(), Platform::LinuxX64);
        let program = std::env::current_exe().expect("the test program");
        let stop = AtomicBool::new(false);
        let (takes, busy) = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let _ = Command::new(&program).arg("--list").stdout(Stdio::null()).stderr(Stdio::null()).status();
                }
            });
            let (began, mut takes, mut busy) = (Instant::now(), 0u32, Vec::new());
            while began.elapsed() < Duration::from_millis(500) {
                match Lock::take(&folder) {
                    Ok(lock) => drop(lock),
                    Err(e) => busy.push(e.to_string()),
                }
                takes += 1;
            }
            stop.store(true, Ordering::Relaxed);
            (takes, busy)
        });
        assert!(takes > 100, "{takes} takes");
        assert!(busy.is_empty(), "{} of {takes} takes refused: {:?}", busy.len(), busy.first());
    }
}
