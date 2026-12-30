use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE: &str = "event-link";
pub const LOCK_FILE: &str = "event-link.lock";

const MAX_FILE: u64 = 85;
// PORT(choice): 180 s, as long as Discord keeps a join for a game it starts; an older one was left by a game that
// ended in that moment, and must not open an event on a later day. The console had no links.
const FRESH_SECONDS: u64 = 180;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn lock_file(app: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(app.join(LOCK_FILE))
}

pub struct Receiver {
    file: PathBuf,
    _lock: File,
}

impl Receiver {
    pub fn claim(app: &Path) -> io::Result<Option<Self>> {
        let lock = lock_file(app)?;
        match ssx_files::try_lock_writers(&lock) {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e),
        }
        let receiver = Receiver { file: app.join(FILE), _lock: lock };
        receiver.take_at(now());
        Ok(Some(receiver))
    }

    pub fn take(&self) -> Option<String> {
        self.take_at(now())
    }

    fn take_at(&self, now: u64) -> Option<String> {
        let mut text = String::new();
        let read = File::open(&self.file).ok()?.take(MAX_FILE + 1).read_to_string(&mut text);
        std::fs::remove_file(&self.file).ok()?;
        read.ok()?;
        let (time, code) = text.split_once(' ')?;
        let age = now.abs_diff(time.parse().ok()?);
        let whole =
            text.len() as u64 <= MAX_FILE && !code.is_empty() && code.bytes().all(|b| b.is_ascii_alphanumeric());
        (whole && age <= FRESH_SECONDS).then(|| code.to_owned())
    }
}

pub fn hand_over(app: &Path, code: &str) -> io::Result<bool> {
    let lock = lock_file(app)?;
    match ssx_files::try_lock_writers(&lock) {
        Ok(()) => return Ok(false),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(e)) => return Err(e),
    }
    let line = format!("{} {code}", now());
    ssx_files::replace(&app.join(FILE), line.as_bytes(), &ssx_files::Options::new()).map_err(io::Error::other)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ava-handover-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_link_reaches_the_running_game_once() {
        let app = folder("once");
        assert!(!hand_over(&app, "0123456789abcdef").unwrap(), "no game runs");
        assert!(!app.join(FILE).exists());
        let game = Receiver::claim(&app).unwrap().expect("the first game");
        assert!(Receiver::claim(&app).unwrap().is_none(), "a second game leaves the links to the first");
        assert_eq!(game.take(), None);
        assert!(hand_over(&app, "0123456789abcdef").unwrap());
        assert_eq!(game.take().as_deref(), Some("0123456789abcdef"));
        assert_eq!(game.take(), None, "once");
        assert!(hand_over(&app, "1").unwrap() && hand_over(&app, "2").unwrap());
        assert_eq!(game.take().as_deref(), Some("2"), "the last link asked for");
        drop(game);
        assert!(!hand_over(&app, "3").unwrap(), "the game ended");
        std::fs::remove_dir_all(&app).unwrap();
    }

    #[test]
    fn a_file_that_is_no_recent_link_is_dropped() {
        let app = folder("bad");
        let game = Receiver::claim(&app).unwrap().unwrap();
        let long = format!("1000 {}", "a".repeat(100));
        for bad in
            ["", "1000", "1000 ", " abc", "x abc", "1000 a b", "1000 a\n", "1000 ../a", "700 abc", "1300 abc", &long]
        {
            std::fs::write(app.join(FILE), bad).unwrap();
            assert_eq!(game.take_at(1000), None, "{bad:?}");
            assert!(!app.join(FILE).exists(), "{bad:?} removed");
        }
        std::fs::write(app.join(FILE), [0xff, 0xfe]).unwrap();
        assert_eq!(game.take_at(1000), None);
        std::fs::write(app.join(FILE), "990 abc").unwrap();
        assert_eq!(game.take_at(1000).as_deref(), Some("abc"));
        drop(game);
        std::fs::write(app.join(FILE), format!("{} abc", now())).unwrap();
        assert_eq!(Receiver::claim(&app).unwrap().unwrap().take(), None);
        std::fs::remove_dir_all(&app).unwrap();
    }
}
