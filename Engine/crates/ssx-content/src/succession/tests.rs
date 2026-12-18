use super::*;
use crate::profile_state::Fields;
use crate::test_dir::TestDir;

fn olds(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn listed(root: &Path, package: &str, kind: FileKind) -> Vec<String> {
    UserFolder::open(root, package).unwrap().list(kind).unwrap().files.into_iter().map(|f| f.file).collect()
}

#[test]
fn user_files_move_or_a_name_twice_refuses_the_plan() {
    let d = TestDir::new("succ-files");
    d.write_bytes("a/image/cover.png", b"a");
    d.write_bytes("b/audio/song.mp3", b"b");
    d.write_bytes("b/image/logo.jpg", b"b");
    d.write_bytes("c/movie/intro.webm", b"c");
    d.write_bytes("merged/image/own.png", b"m");
    let all = olds(&["a", "b", "c", "gone"]);
    let plan = plan_files(&d.0, "merged", &all).unwrap();
    assert_eq!((plan.moves.len(), plan.left.len()), (4, 0));
    assert_eq!(move_files(&d.0, "merged", &plan), Ok(4));
    assert_eq!(listed(&d.0, "merged", FileKind::Image), ["cover.png", "logo.jpg", "own.png"]);
    assert_eq!(listed(&d.0, "merged", FileKind::Audio), ["song.mp3"]);
    assert_eq!(listed(&d.0, "merged", FileKind::Movie), ["intro.webm"]);
    assert!(listed(&d.0, "a", FileKind::Image).is_empty() && !d.0.join("gone").exists());
    d.write_bytes("a/image/own.jpg", b"a again");
    let why = plan_files(&d.0, "merged", &all).unwrap_err();
    assert_eq!(why, "a:user/image/own and merged:user/image/own would be one file");
    d.write_bytes("c/audio/song.ogg", b"c");
    assert!(plan_files(&d.0, "x", &olds(&["merged", "c"])).unwrap_err().contains("user/audio/song"));
    assert!(plan_files(&d.0, "merged", &olds(&["merged"])).is_err(), "not its own successor");
    let full = TestDir::new("succ-full");
    for i in 0..MAX_FILES {
        full.write_bytes(&format!("new/image/p{i}.png"), b"n");
    }
    full.write_bytes("old/image/extra.png", b"o");
    let plan = plan_files(&full.0, "new", &olds(&["old"])).unwrap();
    assert!(plan.moves.is_empty());
    assert_eq!(plan.left[0].what, "user/image/extra");
    assert_eq!(plan.left[0].why, "new holds 1024 files of the kind image at most");
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_files_move_cut_after_any_file_is_finished_by_a_new_plan() {
    let setup = || {
        let d = TestDir::new("succ-cut");
        d.write_bytes("a/image/cover.png", b"a");
        d.write_bytes("b/audio/song.mp3", b"b");
        d.write_bytes("b/image/logo.jpg", b"b2");
        d.write_bytes("c/movie/intro.webm", b"c");
        d.write_bytes("merged/image/own.png", b"m");
        d
    };
    let all = olds(&["a", "b", "c"]);
    let whole = setup();
    let plan = plan_files(&whole.0, "merged", &all).unwrap();
    assert_eq!(move_files(&whole.0, "merged", &plan), Ok(4));
    let end = tree(&whole.0);
    assert_eq!(end.iter().filter(|(p, _)| p.starts_with("merged")).count(), 5, "{end:?}");
    for cut in 0..plan.moves.len() {
        let d = setup();
        let first = plan_files(&d.0, "merged", &all).unwrap();
        for m in &first.moves[..cut] {
            move_file(&d.0, "merged", m).unwrap();
        }
        let again = plan_files(&d.0, "merged", &all).unwrap();
        assert_eq!(again.moves, first.moves[cut..], "cut after {cut}: the rest, nothing refused");
        assert_eq!(move_files(&d.0, "merged", &again), Ok(plan.moves.len() - cut));
        assert_eq!(tree(&d.0), end, "cut after {cut} file(s)");
    }
    let d = setup();
    let first = plan_files(&d.0, "merged", &all).unwrap();
    std::fs::remove_file(d.0.join("b/audio/song.mp3")).unwrap();
    let why = move_files(&d.0, "merged", &first).unwrap_err();
    assert!(why.starts_with("song.mp3 of b: ") && why.ends_with(" (2 moved)"), "{why}");
    let again = plan_files(&d.0, "merged", &all).unwrap();
    assert_eq!(move_files(&d.0, "merged", &again), Ok(1));
    let without: Vec<_> = end.into_iter().filter(|(p, _)| !p.ends_with("song.mp3")).collect();
    assert_eq!(tree(&d.0), without);
}

fn id(s: &str) -> ContentId {
    ContentId::parse(s).unwrap()
}

#[test]
fn a_profiles_entries_are_renamed_or_left_whole() {
    let mut st = ModState::default();
    assert!(st.set(&id("a:board/neon"), "owned", StateValue::Bool(true)));
    assert!(st.set(&id("b:character/kai"), "unlocked", StateValue::Bool(true)));
    assert!(st.set(&id("ssx:character/elise"), "board", StateValue::Text("a:board/neon".into())));
    assert!(st.set(&id("ssx:character/elise"), "suit", StateValue::Text("other:gear/suit".into())));
    assert!(st.set(&id("other:board/x"), "owned", StateValue::Bool(true)));
    assert!(st.set_item(&ItemId::parse("b:item/red").unwrap(), Fields::from([("base".into(), StateValue::Int(1))])));
    assert!(state_has(&st, &olds(&["a"])) && !state_has(&st, &olds(&["zzz"])));
    let all = olds(&["a", "b"]);
    let moved = rename_state(&mut st, "merged", &all).unwrap();
    assert_eq!(moved, StateMoved { entries: 2, items: 1, values: 1 });
    assert!(st.bool(&id("merged:board/neon"), "owned") == Some(true) && st.entries.contains_key(&id("other:board/x")));
    assert_eq!(st.text(&id("ssx:character/elise"), "board"), Some("merged:board/neon"));
    assert_eq!(st.text(&id("ssx:character/elise"), "suit"), Some("other:gear/suit"));
    assert!(st.items.contains_key(&ItemId::parse("merged:item/red").unwrap()));
    assert!(!state_has(&st, &all));
    let before = st.clone();
    assert!(st.set(&id("a:board/neon"), "owned", StateValue::Bool(false)));
    let mut clash = st.clone();
    let why = rename_state(&mut clash, "merged", &all).unwrap_err();
    assert_eq!(why, "a:board/neon renamed would be merged:board/neon, which the profile already holds");
    assert_eq!(clash, st, "nothing changed");
    assert_ne!(before, st);
}

#[test]
fn pending_moves_are_kept_and_checked() {
    let d = TestDir::new("succ-pending");
    let path = app_pending(&d.0);
    assert_eq!(read_pending(&path), Ok(Vec::new()));
    let m = Move { new: "merged".into(), olds: olds(&["a", "b", "c"]) };
    write_pending(&path, std::slice::from_ref(&m)).unwrap();
    assert_eq!(read_pending(&path), Ok(vec![m.clone()]));
    d.write("succession.toml", "format = 1\n[[move]]\nnew = \"a\"\nolds = [\"a\"]\n");
    assert!(read_pending(&path).unwrap_err().contains("not a succession"));
    d.write("succession.toml", "format = 1\n[[move]]\nnew = \"a\"\nolds = [\"b\"]\nevil = 1\n");
    assert!(read_pending(&path).is_err(), "unknown keys refused");
    d.write("succession.toml", "format = 2\nother = 1\n");
    for r in [read_pending(&path).map(drop), write_pending(&path, &[]), write_pending(&path, std::slice::from_ref(&m))]
    {
        assert!(r.unwrap_err().contains("newer version"));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "format = 2\nother = 1\n");
    d.write("succession.toml", "format = 1\n");
    write_pending(&path, &[]).unwrap();
    assert!(!path.exists());
    assert_eq!(profile_pending(Path::new("/p/slot.sav")), Path::new("/p/slot.sav.succession.toml"));
}
