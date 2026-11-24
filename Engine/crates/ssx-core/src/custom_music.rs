//! A port addition for mods: the Custom Music Player's songs folder, followed while the game runs. The game starts the
//! package's song updater (Update Custom Music, `--watch`), which takes in songs added to the folder, removed from it
//! or renamed; the game then mounts the package again and says here what changed. Scripts ask through here
//! (`getCustomMusic`, `getCustomMusicSongs`).

use std::sync::Mutex;

/// How the following is going.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// "off" (not followed), "watching", "updating" or "failed".
    pub state: &'static str,
    /// One more each time a new song list is taken in (0 until the first).
    pub serial: u32,
    /// What went wrong, or the last change.
    pub message: String,
}

static STATUS: Mutex<Option<Status>> = Mutex::new(None);
static SONGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn status() -> Status {
    STATUS.lock().ok().and_then(|g| g.clone()).unwrap_or(Status { state: "off", ..Status::default() })
}

/// The state (and its message), the serial kept.
pub fn set_state(state: &'static str, message: &str) {
    if let Ok(mut g) = STATUS.lock() {
        let s = g.get_or_insert_with(Status::default);
        s.state = state;
        s.message = message.chars().take(1000).collect();
    }
}

/// A new song list taken in: the package's `lib/songs.tsv`, one line a song.
pub fn publish(lines: Vec<String>, message: &str) {
    if let Ok(mut songs) = SONGS.lock() {
        *songs = lines;
    }
    if let Ok(mut g) = STATUS.lock() {
        let s = g.get_or_insert_with(Status::default);
        s.state = "watching";
        s.serial = s.serial.wrapping_add(1);
        s.message = message.chars().take(1000).collect();
    }
}

/// The last song list taken in (empty until the first).
pub fn songs() -> Vec<String> {
    SONGS.lock().map(|g| g.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_list_counts_up_and_keeps_its_lines() {
        assert_eq!(status().state, "off");
        set_state("updating", "");
        publish(vec!["m\tsabc".into()], "1 song");
        let s = status();
        assert_eq!((s.state, s.serial, s.message.as_str()), ("watching", 1, "1 song"));
        assert_eq!(songs(), vec!["m\tsabc".to_string()]);
    }
}
