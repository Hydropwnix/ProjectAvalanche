use std::collections::BTreeMap;
use std::fs;

use ssx_update::disk::Real;

use super::*;
use crate::data_folder::tests::{Scratch, link, players, unpack, without_ours};

fn app(s: &Scratch) -> Vec<&'static str> {
    let ours = vec![
        "app/Profiles/profiles.toml",
        "app/Profiles/0123456789abcdef/ssxvprofile",
        "app/Profiles.lock",
        "app/Mods/snow/mod.toml",
        "app/settings.json",
        "app/identity.key",
        "app/Backups/1/backup.json",
        "app/last-build.json",
        "app/game.log",
        "app/ResourceCache/a",
    ];
    for path in &ours {
        s.put(path, if path.ends_with("settings.json") { "{}" } else { "a program's" });
    }
    for path in ["notes.txt", "app/notes.txt", "app/Screenshots/1.png", "app/LauncherArt/hero.png", "app/Profile/a"] {
        s.put(path, "the player's");
    }
    ours
}

fn without(mut picture: BTreeMap<String, String>, paths: &[&str]) -> BTreeMap<String, String> {
    for path in paths {
        assert!(picture.remove(*path).is_some(), "{path}");
        for (at, _) in path.match_indices('/').filter(|(at, _)| *at > "app".len()) {
            picture.remove(&path[..at]);
        }
    }
    picture
}

#[test]
fn the_words_are_these_and_no_others() {
    let answer = |words: &[&str]| answer(&words.iter().map(OsString::from).collect::<Vec<_>>());
    for other in [&[][..], &["--play"], &["--play", "--uninstall"], &["--uninstalled"], &["--link", "--uninstall"]] {
        assert_eq!(answer(other), None, "{other:?}");
    }
    for refused in [
        &["--uninstall", "--delete-everything"][..],
        &["--uninstall", "--delete-game-data", "C:\\"],
        &["--uninstall-info", "x"],
        &["--link-handler"],
        &["--link-handler", "yes"],
        &["--link-handler", "on", "off"],
    ] {
        assert_eq!(answer(refused), Some(exit::REFUSED), "{refused:?}");
    }
}

#[test]
fn nothing_goes_that_is_not_ticked() {
    let s = Scratch::new("unticked");
    app(&s);
    unpack(&s, "app/GameData");
    let before = s.picture();
    assert_eq!(files(&s.at("app"), None, false, false, &Real), 0);
    assert_eq!(s.picture(), before);
}

#[test]
fn the_game_data_go_alone() {
    let s = Scratch::new("data alone");
    app(&s);
    unpack(&s, "app/GameData");
    players(&s, "app/GameData", true);
    let wanted = without_ours(s.picture(), "app/GameData");
    assert_eq!(files(&s.at("app"), None, true, false, &Real), 0);
    assert_eq!(s.picture(), wanted);
}

#[test]
fn the_players_files_go_alone() {
    let s = Scratch::new("files alone");
    let ours = app(&s);
    unpack(&s, "app/GameData");
    let wanted = without(s.picture(), &ours);
    assert_eq!(files(&s.at("app"), None, false, true, &Real), 0);
    assert_eq!(s.picture(), wanted, "the game data and the pictures stay");
}

#[test]
fn both_go_and_the_folder_when_nothing_else_is_in_it() {
    let s = Scratch::new("both");
    app(&s);
    unpack(&s, "app/GameData");
    for path in ["app/notes.txt", "app/Screenshots", "app/LauncherArt", "app/Profile"] {
        let path = s.at(path);
        if path.is_dir() { fs::remove_dir_all(path).unwrap() } else { fs::remove_file(path).unwrap() }
    }
    assert_eq!(files(&s.at("app"), None, true, true, &Real), 0);
    assert_eq!(s.picture(), BTreeMap::from([("notes.txt".to_owned(), "the player's".to_owned())]));
    assert_eq!(files(&s.at("app"), None, true, true, &Real), 0, "again: there is nothing");
}

#[test]
fn game_data_elsewhere_and_a_dev_builds_copy() {
    let s = Scratch::new("elsewhere");
    let mut ours = app(&s);
    unpack(&s, "drive/Spiele/GameData");
    s.put("drive/Spiele/mine.txt", "the player's");
    let named = serde_json::json!({ "game_data": s.at("drive/Spiele/GameData") }).to_string();
    s.put("app/settings.json", &named);
    let copy = ["app/Dev/dev-copy.json", "app/Dev/settings.json", "app/Dev/Mods/new/mod.toml"];
    for path in copy {
        s.put(path, &named);
    }
    s.put("app/Dev/Screenshots/2.png", "the player's");
    assert_eq!(data_folder::of_app(&s.at("app")).len(), 1);
    ours.extend(copy);
    let mut wanted = without(without_ours(s.picture(), "drive/Spiele/GameData"), &ours);
    wanted.insert("app/Dev".into(), "folder".into());
    assert_eq!(files(&s.at("app"), None, true, true, &Real), 0);
    assert_eq!(s.picture(), wanted);
}

#[test]
fn no_link_is_gone_through() {
    let s = Scratch::new("links");
    app(&s);
    s.put("outside/precious.txt", "the player's");
    s.put("outside/setup.json", "the player's");
    link(&s.at("outside"), &s.at("app/Mods/linked"));
    link(&s.at("outside"), &s.at("app/DLC"));
    link(&s.at("outside"), &s.at("app/GameData"));
    assert_eq!(files(&s.at("app"), None, true, true, &Real), 0);
    let left = s.picture();
    assert_eq!(left["outside/precious.txt"], "the player's");
    assert_eq!(left["outside/setup.json"], "the player's");
    assert!(!left.contains_key("app/DLC") && !left.contains_key("app/Mods"), "the links themselves are his mods");
    assert_eq!(left["app/GameData"], "link", "no game data of ours behind it: the link stays too");
}

#[test]
fn what_cannot_be_deleted_is_said() {
    let s = Scratch::new("left");
    app(&s);
    unpack(&s, "app/GameData");
    fs::write(s.at("app/GameData/content.tsv"), "damaged").unwrap();
    let store = Store::new(s.at("app"));
    let held = setup_profile(&store);
    let before = s.picture();
    assert_eq!(files(&s.at("app"), None, true, true, &Real), LEFT_DATA | LEFT_PLAYER, "a game plays a profile");
    assert_eq!(s.picture().keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>());
    drop(held);
    assert_eq!(files(&s.at("app"), None, true, true, &Real), LEFT_DATA);
    assert!(!s.at("app/Profiles").exists() && s.at("app/GameData/big").exists());
    assert!(said(&s.at("app")).contains("game_data="), "the player is told where they are");
}

fn setup_profile(store: &Store) -> profiles::Lease {
    fs::remove_dir_all(store.dir()).unwrap();
    store.open().unwrap();
    let (_, id) = store.create("Rider").unwrap();
    store.lease(Some(&id)).unwrap().0
}

#[test]
fn the_note_goes_only_when_it_names_this_install() {
    let s = Scratch::new("note");
    app(&s);
    let (here, other) = (s.at("here"), s.at("other"));
    for (named, stays) in [(&here, false), (&other, true)] {
        note::write(&s.at("app"), named, &Real).unwrap();
        assert_eq!(files(&s.at("app"), Some(&here), false, false, &Real), 0);
        assert_eq!(s.at("app").join(note::FILE).exists(), stays);
    }
}

#[test]
fn the_answer_the_uninstaller_reads() {
    let s = Scratch::new("said");
    let plain = |path: &str| place::without_mark(s.at(path)).display().to_string();
    let ours = app(&s);
    let bytes: usize =
        ours.iter().map(|path| if path.ends_with("settings.json") { 2 } else { "a program's".len() }).sum();
    let first = format!("answer=1\nplayer_folder={}\nplayer_bytes={bytes}\n", plain("app"));
    assert_eq!(said(&s.at("app")), first);
    unpack(&s, "app/GameData");
    let data: u64 = crate::data_folder::tests::UNPACKED.iter().map(|path| path.len() as u64).sum();
    let more = format!("game_data={}\ngame_data_bytes={data}\n", plain("app/GameData"));
    assert_eq!(said(&s.at("app")), first + &more);
}

#[test]
fn setups_links_are_the_players_choice() {
    let s = Scratch::new("choice");
    let settings =
        || serde_json::from_str::<serde_json::Value>(&fs::read_to_string(s.at("app/settings.json")).unwrap());
    assert_eq!(keep_choice(&s.at("app"), true), Ok("the choice stands".into()));
    assert!(!s.at("app").exists(), "the default needs no file");
    keep_choice(&s.at("app"), false).unwrap();
    assert_eq!(settings().unwrap(), serde_json::json!({ "game_links": false }));
    s.put("app/settings.json", r#"{"vsync": false, "game_links": false}"#);
    keep_choice(&s.at("app"), true).unwrap();
    assert_eq!(settings().unwrap(), serde_json::json!({ "vsync": false, "game_links": true }));
    s.put("app/settings.json", "{ broken");
    assert!(keep_choice(&s.at("app"), true).is_err());
    assert_eq!(fs::read_to_string(s.at("app/settings.json")).unwrap(), "{ broken", "left as it was");
}
