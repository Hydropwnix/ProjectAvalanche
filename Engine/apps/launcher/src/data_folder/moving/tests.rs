use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::Ordering;

use ssx_install::machine::Real as ThisPc;
use ssx_update::disk::Real;

use super::*;
use crate::data_folder::tests::{Cut, Scratch, UNPACKED, link, players, unpack};

fn app_with_data(s: &Scratch) -> PathBuf {
    s.put("app/settings.json", r#"{"language": "de"}"#);
    unpack(s, "app/GameData");
    s.at("app")
}

fn quiet(_: &Now) {}

fn planned(app: &Path, picked: &Path) -> Planned {
    match plan(app, &setup::data_dir_of(app), picked, &ThisPc) {
        Ok(Plan::Move(planned)) => planned,
        other => panic!("{other:?}"),
    }
}

fn named(app: &Path) -> Option<String> {
    let members = settings_file::read_object(&app.join(SETTINGS)).unwrap();
    assert_eq!(members["language"], "de", "the other settings stay");
    members.get("game_data").and_then(Value::as_str).map(str::to_owned)
}

fn without_data(picture: BTreeMap<String, String>, at: &str) -> BTreeMap<String, String> {
    let mut kept = crate::data_folder::tests::without_ours(picture, at);
    kept.remove("app/settings.json");
    kept
}

#[test]
fn on_one_drive_the_folder_is_renamed() {
    let s = Scratch::new("rename");
    let app = app_with_data(&s);
    s.put("drive/mine.txt", "the player's");
    let planned = planned(&app, &s.at("drive/Spiele"));
    assert_eq!((planned.way, planned.others, planned.to.clone()), (Way::Rename, false, s.at("drive/Spiele")));
    let renamed = |path: String| path.replace("app/GameData", "drive/Spiele");
    let mut wanted: BTreeMap<_, _> = s.picture().into_iter().map(|(path, what)| (renamed(path), what)).collect();
    let moved = start(&app, &planned, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    assert_eq!((moved.way, moved.left), (Way::Rename, None));
    let mut now = s.picture();
    for picture in [&mut wanted, &mut now] {
        picture.remove("app/settings.json");
    }
    assert_eq!(now, wanted);
    assert_eq!(named(&app).as_deref(), s.at("drive/Spiele").to_str());
    assert!(pending(&app).unwrap().is_none());
}

#[test]
fn the_players_files_stay_where_they_are() {
    let s = Scratch::new("copy");
    let app = app_with_data(&s);
    players(&s, "app/GameData", true);
    s.put("drive/Spiele/theirs.txt", "the player's");
    let planned = planned(&app, &s.at("drive/Spiele"));
    assert_eq!((planned.way, planned.others), (Way::Copy, true));
    assert_eq!(planned.to, s.at("drive/Spiele/GameData"), "a folder of their own beside the player's files");
    let before = s.picture();
    let moved = start(&app, &planned, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    assert_eq!((moved.way, moved.left), (Way::Copy, None));
    let now = s.picture();
    let kept = without_data(before.clone(), "app/GameData");
    assert!(kept.iter().all(|(path, what)| now.get(path) == Some(what)), "the player's files: {now:#?}");
    for path in UNPACKED {
        assert_eq!(now[&format!("drive/Spiele/GameData/{path}")], before[&format!("app/GameData/{path}")]);
        assert!(!now.contains_key(&format!("app/GameData/{path}")));
    }
    assert!(folder::state(&s.at("drive/Spiele/GameData")).is_complete());
    assert_eq!(named(&app).as_deref(), s.at("drive/Spiele/GameData").to_str());
}

#[test]
fn back_to_the_default() {
    let s = Scratch::new("back");
    let app = app_with_data(&s);
    let away = planned(&app, &s.at("drive/Spiele"));
    start(&app, &away, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    let back = planned(&app, &s.at("app/GameData"));
    start(&app, &back, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    assert_eq!(named(&app), None);
    assert!(folder::state(&s.at("app/GameData")).is_complete());
}

#[test]
fn a_dev_copys_settings_follow() {
    let s = Scratch::new("dev copy");
    let app = app_with_data(&s);
    let data = s.at("app/GameData");
    let names = |what: &Path| serde_json::json!({ "language": "de", "game_data": what }).to_string();
    s.put("app/Dev/dev-copy.json", r#"{"format": 1}"#);
    s.put("app/Dev/settings.json", &names(&data));
    let away = planned(&s.at("app/Dev"), &s.at("drive/Spiele"));
    start(&s.at("app/Dev"), &away, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    for app in [app.clone(), s.at("app/Dev")] {
        assert_eq!(named(&app).as_deref(), s.at("drive/Spiele").to_str());
    }
    s.put("app/Dev/settings.json", &names(&s.at("elsewhere")));
    let back = planned(&app, &data);
    start(&app, &back, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    assert_eq!(named(&s.at("app/Dev")).as_deref(), s.at("elsewhere").to_str());
}

fn whole(dir: &Path) -> bool {
    matches!(folder::state(dir), State::Complete { marked: true, .. })
}

#[test]
fn a_cut_move_goes_on() {
    for others in [false, true] {
        let mut ended = false;
        for step in 0..60 {
            let s = Scratch::new("cut move");
            let app = app_with_data(&s);
            players(&s, "app/GameData", others);
            s.put("drive/mine.txt", "the player's");
            let planned = planned(&app, &s.at("drive/Spiele"));
            let kept = without_data(s.picture(), "app/GameData");
            let cut = start(&app, &planned, &Cut::after(step), &AtomicBool::new(false), &mut quiet);
            let now = s.picture();
            assert!(kept.iter().all(|(path, what)| now.get(path) == Some(what)), "{others} {step}");
            assert!(whole(&s.at("app/GameData")) || whole(&s.at("drive/Spiele")), "{others} {step}");
            if cut.as_ref().is_ok_and(|moved| moved.left.is_none()) {
                ended = true;
                break;
            }
            if pending(&app).unwrap().is_some() {
                let moved = go_on(&app, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
                assert_eq!(moved.left, None, "{others} {step}");
            }
            assert!(pending(&app).unwrap().is_none());
            let now = s.picture();
            assert!(kept.iter().all(|(path, what)| now.get(path) == Some(what)), "{others} {step}");
            match named(&app) {
                Some(to) => assert!(whole(Path::new(&to)) && !whole(&s.at("app/GameData")), "{others} {step}"),
                None => assert!(whole(&s.at("app/GameData")), "{others} {step}: the journal was not written"),
            }
        }
        assert!(ended, "{others}: never ended without a cut");
    }
}

#[test]
fn a_stopped_copy_is_undone() {
    let s = Scratch::new("undo");
    let app = app_with_data(&s);
    players(&s, "app/GameData", true);
    s.put("drive/mine.txt", "the player's");
    let planned = planned(&app, &s.at("drive/Spiele"));
    let before = s.picture();
    let cancel = AtomicBool::new(false);
    let stopped = start(&app, &planned, &Real, &cancel, &mut |now| {
        if now.done > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(stopped.unwrap_err().contains("stopped"));
    assert!(pending(&app).unwrap().is_some());
    assert!(plan(&app, &s.at("app/GameData"), &s.at("other"), &ThisPc).is_err_and(|why| why == Why::Pending));
    s.put("drive/Spiele/new.txt", "the player's, made meanwhile");
    undo(&app, &Real).unwrap();
    let mut wanted = before;
    wanted.insert("drive/Spiele".into(), "folder".into());
    wanted.insert("drive/Spiele/new.txt".into(), "the player's, made meanwhile".into());
    assert_eq!(s.picture(), wanted);
    assert!(pending(&app).unwrap().is_none());
    assert_eq!(named(&app), None);
}

#[test]
fn links_lead_nowhere_they_should_not() {
    let s = Scratch::new("move links");
    let app = app_with_data(&s);
    s.put("outside/precious.txt", "the player's");
    link(&s.at("outside"), &s.at("app/GameData/mine"));
    s.put("big drive/x.txt", "the player's");
    link(&s.at("big drive"), &s.at("app/shortcut"));
    let planned = planned(&app, &s.at("app/shortcut/SSX"));
    assert_eq!((planned.to.clone(), planned.way), (s.at("big drive/SSX"), Way::Copy));
    start(&app, &planned, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    let now = s.picture();
    assert_eq!(now["outside/precious.txt"], "the player's");
    assert_eq!(now["app/GameData/mine"], "link", "the link stays in the old folder");
    assert!(!now.contains_key("big drive/SSX/mine"));
    assert!(whole(&s.at("big drive/SSX")));
}

#[test]
fn where_the_game_data_cannot_go() {
    let s = Scratch::new("refused moves");
    let app = app_with_data(&s);
    let from = s.at("app/GameData");
    let refused = |picked: &Path| plan(&app, &setup::data_dir_of(&app), picked, &ThisPc).unwrap_err();
    assert_eq!(refused(&from), Why::Same);
    assert!(matches!(refused(&s.at("app/GameData/big/x")), Why::Refused(Refusal::InsidePlayerFolder(_))));
    let away = planned(&app, &s.at("drive/Spiele"));
    start(&app, &away, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    assert_eq!(refused(&s.at("drive/Spiele")), Why::Same);
    assert_eq!(refused(&s.at("drive/Spiele/big/x")), Why::Inside);
    let back = planned(&app, &from);
    start(&app, &back, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
    unpack(&s, "other/GameData");
    assert_eq!(plan(&app, &from, &s.at("other/GameData"), &ThisPc), Ok(Plan::Use(s.at("other/GameData"))));
    fs::write(s.at("other/GameData/setup.json"), r#"{"format": 2, "complete": false, "finished": {}}"#).unwrap();
    assert_eq!(refused(&s.at("other/GameData")), Why::OtherData(s.at("other/GameData")));
    assert!(matches!(refused(&s.at("app/Profiles")), Why::Refused(Refusal::InsidePlayerFolder(_))));
    fs::write(s.at("app/GameData/content.tsv"), "damaged").unwrap();
    assert!(matches!(refused(&s.at("drive")), Why::NotWhole(_)));
}

#[test]
fn not_while_the_game_runs() {
    let s = Scratch::new("move playing");
    let app = app_with_data(&s);
    let store = ssx_assets::profiles::Store::new(&app);
    store.open().unwrap();
    let (_, id) = store.create("Rider").unwrap();
    let lease = store.lease(Some(&id)).unwrap().0;
    let planned = planned(&app, &s.at("drive/Spiele"));
    let before = s.picture();
    let why = start(&app, &planned, &Real, &AtomicBool::new(false), &mut quiet).unwrap_err();
    assert!(why.contains("running"), "{why}");
    assert_eq!(s.picture(), before);
    drop(lease);
    start(&app, &planned, &Real, &AtomicBool::new(false), &mut quiet).unwrap();
}

#[test]
fn a_journal_that_is_not_this_folders() {
    let s = Scratch::new("journals");
    let app = app_with_data(&s);
    let (from, to) = (s.at("app/GameData"), s.at("drive/x"));
    let journal = |settings: &str| serde_json::json!({ "format": 1, "from": from, "to": to, "index": "0", "settings": [{ "app": settings, "was": null }] });
    let cases = [
        journal(&s.at("elsewhere").display().to_string()),
        journal("relative"),
        serde_json::json!({ "format": 2 }),
        serde_json::json!({ "format": 1, "from": "a", "to": to, "index": "0", "settings": [] }),
        serde_json::json!({ "format": 1, "from": from, "to": from.join("x"), "index": "0", "settings": [] }),
        serde_json::json!({ "format": 1, "from": from, "to": to, "index": "0", "settings": [], "more": 1 }),
    ];
    for case in cases {
        s.put(&format!("app/{JOURNAL}"), &case.to_string());
        let before = s.picture();
        assert!(pending(&app).is_err(), "{case}");
        assert!(go_on(&app, &Real, &AtomicBool::new(false), &mut quiet).is_err(), "{case}");
        assert!(undo(&app, &Real).is_err(), "{case}");
        assert_eq!(s.picture(), before, "{case}");
    }
}
