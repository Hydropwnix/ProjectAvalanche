//! A port addition for mods: the Custom Music Player's songs folder, followed while the game runs. Update Custom Music
//! leaves `watch.txt` in the package's folder (its Python and its script); the game starts it with `--watch`, hidden,
//! and it takes in the songs added to the folder, removed from it or renamed while the game runs. Each time it changed
//! the package, the game mounts the package again (the music and sounds are decided again: `AudioFollowPlugin`) and
//! hands the new song list to the player (`ssx_core::custom_music`). The updater ends with the game (its input closes).
//! (Its lines go to the game's log through `ssx_core::eprintln!`: it starts before the game's logger does.)

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use ssx_assets::content::GameContent;
use ssx_content::{ContentId, Kind, PackageSource};
use ssx_core::custom_music as cm;

/// The package's name (its folder's resource.toml).
pub const MOD: &str = "custom-music";
const WATCH_FILE: &str = "watch.txt";
const SONGS_FILE: &str = "lib/songs.tsv";

/// The updater, held while the game runs (its input stays open: it ends when the game does).
static UPDATER: Mutex<Option<Child>> = Mutex::new(None);

/// Starts following the songs folder; false when the package's updater can't be started (no watch.txt yet, or its
/// Python gone: then the songs change only with Update Custom Music and a restart, as before).
pub fn start(content: Arc<GameContent>, app_dir: &Path, folder: &str) -> bool {
    let dir = app_dir.join(ssx_assets::content::mods::MODS_DIR).join(folder);
    let Ok(text) = std::fs::read_to_string(dir.join(WATCH_FILE)) else {
        ssx_core::eprintln!("custom-music: no {WATCH_FILE} in the package (run Update Custom Music once): the songs folder isn't followed");
        return false;
    };
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (Some(python), Some(script)) = (lines.next(), lines.next()) else {
        ssx_core::eprintln!("custom-music: {WATCH_FILE} doesn't name the Python and the updater: the songs folder isn't followed");
        return false;
    };
    let (python, script) = (PathBuf::from(python), PathBuf::from(script));
    // (only the script checked: a Python from the Microsoft Store is an alias that only starts)
    if !script.is_file() {
        ssx_core::eprintln!(
            "custom-music: {} isn't there: the songs folder isn't followed (run Update Custom Music once)",
            script.display()
        );
        return false;
    }
    let mut cmd = Command::new(&python);
    cmd.arg("-u")
        .arg(&script)
        .arg("--watch")
        .current_dir(script.parent().unwrap_or(Path::new(".")))
        .env("PROJECT_AVALANCHE_HOME", app_dir)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            ssx_core::eprintln!("custom-music: the song updater didn't start ({}): {e}", python.display());
            cm::set_state("failed", &format!("the song updater didn't start: {e}"));
            return false;
        }
    };
    let Some(out) = child.stdout.take() else { return false };
    if let Ok(mut held) = UPDATER.lock() {
        *held = Some(child);
    }
    cm::set_state("watching", "");
    ssx_core::eprintln!("custom-music: following the songs folder ({})", script.display());
    let known = music_ids(&dir);
    let spawned = std::thread::Builder::new().name("custom-music".into()).spawn(move || {
        let mut known = known;
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            let (word, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
            match word {
                "@@working" => cm::set_state("updating", rest),
                "@@same" => cm::set_state("watching", ""),
                "@@updated" => known = take_in(&content, &dir, known, rest),
                "@@failed" => {
                    ssx_core::eprintln!("custom-music: {rest}");
                    cm::set_state("failed", rest);
                }
                _ if !line.trim().is_empty() => ssx_core::eprintln!("custom-music: {line}"),
                _ => {}
            }
        }
        cm::set_state("off", "the song updater stopped");
        ssx_core::eprintln!("custom-music: the song updater stopped");
    });
    if let Err(e) = spawned {
        ssx_core::eprintln!("custom-music: {e}");
        return false;
    }
    true
}

/// The package's songs (its music ids).
fn music_ids(dir: &Path) -> BTreeSet<ContentId> {
    PackageSource::open(dir)
        .map(|p| p.manifest.content_ids().filter(|id| id.kind() == Kind::Music).cloned().collect())
        .unwrap_or_default()
}

/// The updated package mounted again in place of the old, and its song list handed to the player.
fn take_in(content: &GameContent, dir: &Path, known: BTreeSet<ContentId>, message: &str) -> BTreeSet<ContentId> {
    let source = match PackageSource::open(dir) {
        Ok(s) => s,
        Err(e) => {
            ssx_core::eprintln!("custom-music: the updated package can't be read: {e}");
            cm::set_state("failed", &format!("the updated package can't be read: {e}"));
            return known;
        }
    };
    let now: BTreeSet<ContentId> =
        source.manifest.content_ids().filter(|id| id.kind() == Kind::Music).cloned().collect();
    let changed: BTreeSet<ContentId> = known.union(&now).cloned().collect();
    content.swap_dev_package(None, source, changed);
    let songs = std::fs::read_to_string(dir.join(SONGS_FILE))
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default();
    cm::publish(songs, message);
    ssx_core::eprintln!("custom-music: the songs folder taken in ({} songs): {message}", now.len());
    now
}
