use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::*;
use crate::app_folder::{AppFolder, Source};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ssx-copy-in-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("old")).unwrap();
        std::fs::create_dir_all(dir.join("new")).unwrap();
        Scratch(dir)
    }

    fn old(&self) -> PathBuf {
        self.0.join("old")
    }

    fn new_dir(&self) -> PathBuf {
        self.0.join("new")
    }

    fn folder(&self, source: Source) -> AppFolder {
        AppFolder {
            path: self.new_dir(),
            source,
            program_dir: None,
            recomplauncher: false,
            ignored: Vec::new(),
            dev_copy_of: None,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for (rel, kind, _) in walk(dir).unwrap() {
        if kind == Kind::File {
            out.push((rel.clone(), std::fs::read(dir.parent().unwrap().join(&rel)).unwrap()));
        }
    }
    out.sort();
    out
}

const LIST: &[u8] = b"format = 1\n\n[[mods]]\nfolder = \"snow\"\nenabled = true\n";

fn player(old: &Path) {
    Store::new(old).open().unwrap();
    write(&old.join("Mods/snow/resource.toml"), b"[resource]\nname = \"snow\"\nversion = \"1.0.0\"\napi = 1\n");
    write(&old.join(crate::content::mods::ENABLED_FILE), LIST);
    write(&old.join("identity.key"), b"secret");
    write(&old.join("GameData/big/x.big"), &[7u8; 4096]);
    write(&old.join("game.log"), b"log");
    let settings = json!({
        "iso": "/discs/ssx.iso",
        "vsync": false,
        "host": {"folder": old.join("Server").to_str().unwrap(), "port": 7777},
        "display": {"mode": "Windowed"}
    });
    write(&old.join(SETTINGS), serde_json::to_string_pretty(&settings).unwrap().as_bytes());
}

#[test]
fn the_offer_comes_only_for_a_new_folder_beside_the_program() {
    let s = Scratch::new("offer");
    player(&s.old());
    assert_eq!(offer(&s.folder(Source::System), Ok(s.old())), None, "the system folder itself");
    assert_eq!(offer(&s.folder(Source::Home), Ok(s.old())), None, "PROJECT_AVALANCHE_HOME: the user's own");
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).expect("offered");
    let names: Vec<_> = o.items.iter().map(|f| f.item.name).collect();
    assert_eq!(names, ["Profiles", "Mods", "mods.toml", "identity.key"]);
    assert!(o.settings && o.blocked.is_none());
    assert_eq!(o.game_data.as_ref().map(|g| (g.bytes, g.files)), Some((4096, 1)));
    write(&s.new_dir().join("GameData/setup.json"), b"{}");
    write(&s.new_dir().join(SETTINGS), b"{\"iso\": \"/other.iso\"}");
    let o = offer(&s.folder(Source::RecompLauncherEnv), Ok(s.old())).expect("offered");
    assert_eq!(o.game_data, None);
    std::fs::create_dir(s.new_dir().join("Mods")).unwrap();
    assert_eq!(offer(&s.folder(Source::Portable), Ok(s.old())), None);
    std::fs::remove_dir(s.new_dir().join("Mods")).unwrap();
    assert_eq!(offer(&s.folder(Source::Portable), Ok(s.new_dir())), None);
}

#[test]
fn game_data_named_elsewhere_is_not_offered() {
    let s = Scratch::new("elsewhere");
    player(&s.old());
    write(&s.old().join(SETTINGS), b"{\"game_data\": \"/mnt/ssx\"}");
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).unwrap();
    assert_eq!(o.game_data, None);
}

#[cfg(unix)]
#[test]
fn a_link_in_the_old_folder_blocks_the_copy() {
    let s = Scratch::new("link");
    player(&s.old());
    std::os::unix::fs::symlink("/etc/passwd", s.old().join("Mods/evil")).unwrap();
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).unwrap();
    assert!(o.blocked.as_deref().is_some_and(|b| b.contains("link")), "{o:?}");
    let e = copy(&o, None, &AtomicBool::new(false), &|_| {}).unwrap_err();
    assert!(e.contains("link"), "{e}");
    assert!(!has_player_data(&s.new_dir()));
}

#[test]
fn the_copy_takes_the_players_files_and_leaves_the_old_folder_as_it_was() {
    let s = Scratch::new("copy");
    player(&s.old());
    write(&s.new_dir().join(SETTINGS), b"{\"iso\": \"/rl/ssx.iso\", \"display\": {\"monitor\": \"DP-1\"}}");
    let before = tree(&s.old());
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).unwrap();
    let seen = std::sync::Mutex::new(Vec::new());
    let copied = copy(&o, Some(GameDataChoice::Copy), &AtomicBool::new(false), &|p| seen.lock().unwrap().push(p))
        .expect("copied");
    let after: Vec<_> = tree(&s.old()).into_iter().filter(|(p, _)| !p.ends_with("in-use.lock")).collect();
    let before: Vec<_> = before.into_iter().filter(|(p, _)| !p.ends_with("in-use.lock")).collect();
    assert_eq!(before, after, "the old folder is only read");
    assert!(copied.items.contains(&"Profiles") && copied.items.contains(&GAME_DATA), "{copied:?}");
    assert_eq!(std::fs::read(s.new_dir().join("identity.key")).unwrap(), b"secret");
    assert_eq!(std::fs::read(s.new_dir().join("GameData/big/x.big")).unwrap(), [7u8; 4096]);
    assert!(!s.new_dir().join("game.log").exists(), "logs stay");
    assert!(Store::new(s.new_dir()).read().unwrap().is_some(), "the profiles list reads in the new folder");
    let last = seen.lock().unwrap().last().copied().unwrap();
    assert_eq!(last.done, last.total);
    let merged = ssx_config::settings_file::read_object(&s.new_dir().join(SETTINGS)).unwrap();
    assert_eq!(merged["iso"], "/rl/ssx.iso", "the new folder's own member stays");
    assert_eq!(merged["vsync"], false, "the old folder's fills in");
    assert_eq!(merged["display"], json!({"monitor": "DP-1", "mode": "Windowed"}), "merged member by member");
    assert_eq!(merged["host"], json!({"port": 7777}), "the Host folder in the old folder: the default now");
    assert!(merged.get("game_data").is_none());
    for name in [STAGING, READY, KEPT] {
        assert!(!s.new_dir().join(name).exists(), "{name}");
    }
}

#[test]
fn the_game_data_used_where_it_is_is_named() {
    let s = Scratch::new("where");
    player(&s.old());
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).unwrap();
    copy(&o, Some(GameDataChoice::UseWhereItIs), &AtomicBool::new(false), &|_| {}).unwrap();
    assert!(!s.new_dir().join(GAME_DATA).exists());
    let merged = ssx_config::settings_file::read_object(&s.new_dir().join(SETTINGS)).unwrap();
    assert_eq!(merged["game_data"], s.old().join(GAME_DATA).to_str().unwrap());
}

#[test]
fn a_profile_played_or_a_stop_copies_nothing() {
    let s = Scratch::new("busy");
    player(&s.old());
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).unwrap();
    let (lease, _) = Store::new(s.old()).lease(None).unwrap();
    let e = copy(&o, Some(GameDataChoice::Copy), &AtomicBool::new(false), &|_| {}).unwrap_err();
    assert!(e.contains("a game plays"), "{e}");
    drop(lease);
    let e = copy(&o, Some(GameDataChoice::Copy), &AtomicBool::new(true), &|_| {}).unwrap_err();
    assert!(e.contains("stopped"), "{e}");
    assert!(!has_player_data(&s.new_dir()) && !s.new_dir().join(STAGING).exists());
    assert!(offer(&s.folder(Source::Portable), Ok(s.old())).is_some(), "offered again");
}

#[test]
fn a_cut_copy_is_removed_or_finished() {
    let s = Scratch::new("recover");
    write(&s.new_dir().join(STAGING).join("Profiles/x"), b"half");
    assert_eq!(recover(&s.new_dir()).unwrap(), Copied::default());
    assert!(!s.new_dir().join(STAGING).exists() && !s.new_dir().join("Profiles").exists());
    write(&s.new_dir().join(READY).join("mods.toml"), b"m");
    write(&s.new_dir().join(READY).join("Tuner/tuner.bin"), b"t");
    write(&s.new_dir().join(READY).join(SETTINGS), b"{\"vsync\": false, \"iso\": \"/old.iso\"}");
    write(&s.new_dir().join("Tuner/tuner.bin"), b"own");
    write(&s.new_dir().join(SETTINGS), b"{\"iso\": \"/new.iso\"}");
    let copied = recover(&s.new_dir()).unwrap();
    assert_eq!(std::fs::read(s.new_dir().join("mods.toml")).unwrap(), b"m");
    assert_eq!(std::fs::read(s.new_dir().join("Tuner/tuner.bin")).unwrap(), b"own", "the new folder's own stays");
    assert_eq!(std::fs::read(s.new_dir().join(KEPT).join("Tuner/tuner.bin")).unwrap(), b"t", "and the copy's is kept");
    let merged = ssx_config::settings_file::read_object(&s.new_dir().join(SETTINGS)).unwrap();
    assert_eq!((&merged["iso"], &merged["vsync"]), (&json!("/new.iso"), &json!(false)));
    assert!(copied.notes.iter().any(|n| n.contains("Tuner")), "{copied:?}");
    assert!(!s.new_dir().join(READY).exists());
}

#[test]
fn the_old_settings_for_the_new_folder() {
    let from = Path::new("/old");
    let default = from.join(GAME_DATA);
    let obj = |v: serde_json::Value| v.as_object().unwrap().clone();
    let named = obj(json!({"game_data": default.to_str().unwrap()}));
    let custom = obj(json!({"game_data": "/mnt/ssx"}));
    let none = obj(json!({}));
    let gd = |m: &Map<String, Json>| m.get("game_data").cloned();
    let at_default = Some(json!(default.to_str().unwrap()));
    assert_eq!(gd(&for_new_folder(named.clone(), from, Some(GameDataChoice::Copy), true)), None);
    assert_eq!(gd(&for_new_folder(named.clone(), from, None, false)), None, "set up again");
    assert_eq!(gd(&for_new_folder(none.clone(), from, Some(GameDataChoice::UseWhereItIs), false)), at_default);
    assert_eq!(gd(&for_new_folder(custom.clone(), from, None, false)), Some(json!("/mnt/ssx")));
    assert_eq!(gd(&for_new_folder(custom, from, None, true)), None, "the new folder's own game data wins");
    let host = obj(json!({"host": {"folder": "/srv/server", "port": 1}}));
    assert_eq!(for_new_folder(host.clone(), from, None, false), host, "a Host folder elsewhere stays");
}

#[test]
fn a_dev_builds_copy_is_made_once() {
    use crate::app_folder::backup::Build;
    use crate::app_folder::dev;
    let dev_build = Build { version: "0.6.0-dev".into(), number: Some(230) };
    let s = Scratch::new("dev");
    player(&s.old());
    let before = tree(&s.old());
    let copy = s.old().join(dev::FOLDER);
    let names: Vec<_> = dev::offer(&s.old()).unwrap().items.iter().map(|f| f.item.name).collect();
    assert_eq!(names, ["Profiles", "Mods", "mods.toml", "identity.key"]);
    dev::make(&s.old(), &dev_build, &|_| {}).unwrap();
    assert!(dev::is_copy(&copy) && dev::offer(&s.old()).is_none() && dev::of(&copy) == copy);
    assert!(dev::filled(&copy));
    assert_eq!(std::fs::read(copy.join("mods.toml")).unwrap(), LIST);
    assert!(!copy.join(GAME_DATA).exists());
    let settings = ssx_config::settings_file::read_object(&copy.join(SETTINGS)).unwrap();
    assert_eq!(settings["game_data"].as_str(), s.old().join(GAME_DATA).to_str(), "used where it is");
    assert_eq!(settings["host"], json!({ "port": 7777 }));
    let left: Vec<_> = tree(&s.old()).into_iter().filter(|(p, _)| !p.starts_with("old/Dev")).collect();
    assert_eq!(left, before, "the others' files are as they were");
    write(&copy.join("identity.key"), b"dev's");
    write(&s.old().join("identity.key"), b"newer");
    dev::make(&s.old(), &dev_build, &|_| {}).unwrap();
    assert_eq!(std::fs::read(copy.join("identity.key")).unwrap(), b"dev's");
    std::fs::remove_dir_all(&copy).unwrap();
    write(&copy.join(STAGING).join("mods.toml"), b"half");
    dev::make(&s.old(), &dev_build, &|_| {}).unwrap();
    assert_eq!(std::fs::read(copy.join("identity.key")).unwrap(), b"newer");
    std::fs::remove_file(copy.join(dev::MARK)).unwrap();
    std::fs::create_dir(copy.join(READY)).unwrap();
    std::fs::rename(copy.join("identity.key"), copy.join(READY).join("identity.key")).unwrap();
    dev::make(&s.old(), &dev_build, &|_| {}).unwrap();
    assert!(dev::is_copy(&copy) && copy.join("identity.key").is_file() && !copy.join(READY).exists());
    let empty = Scratch::new("dev-empty");
    dev::make(&empty.old(), &dev_build, &|_| {}).unwrap();
    assert!(dev::is_copy(&empty.old().join(dev::FOLDER)));
    #[cfg(unix)]
    {
        let linked = Scratch::new("dev-link");
        player(&linked.old());
        std::os::unix::fs::symlink("/etc", linked.old().join("Mods/etc")).unwrap();
        assert!(dev::make(&linked.old(), &dev_build, &|_| {}).unwrap_err().contains("is a link"));
        assert!(!dev::is_copy(&linked.old().join(dev::FOLDER)));
    }
}

#[test]
fn a_copy_keeps_the_mods_switched_on() {
    use crate::app_folder::backup::Build;
    use crate::app_folder::dev;
    use crate::content::mods::{ORIGINS_FILE, open_enabled_except};
    let extra: [(&str, &[u8]); 3] = [
        (ORIGINS_FILE, b"format = 1\n"),
        (ssx_content::succession::APP_PENDING_FILE, b"format = 1\n"),
        ("ModFiles/snow/picture/me.png", b"the player's picture"),
    ];
    let s = Scratch::new("mods");
    player(&s.old());
    for (name, bytes) in extra {
        write(&s.old().join(name), bytes);
    }
    assert_eq!(open_enabled_except(&s.old(), None).sources().len(), 1, "the old folder mounts its mod");
    let o = offer(&s.folder(Source::Portable), Ok(s.old())).unwrap();
    copy(&o, None, &AtomicBool::new(false), &|_| {}).unwrap();
    dev::make(&s.old(), &Build { version: "0.6.0-dev".into(), number: Some(230) }, &|_| {}).unwrap();
    for to in [s.new_dir(), s.old().join(dev::FOLDER)] {
        assert_eq!(open_enabled_except(&to, None).sources().len(), 1, "{} mounts it too", to.display());
        for (name, bytes) in extra {
            assert_eq!(std::fs::read(to.join(name)).unwrap(), bytes, "{name} in {}", to.display());
        }
    }
}
