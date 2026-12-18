use std::cell::Cell;

use ssx_core::layout::{LAUNCHER, file_name};
use ssx_update::disk::Real;

use super::*;
use crate::found::contents;
use crate::place::tests::{Scratch, link};
use crate::{GAME_DATA, NAME};

fn here() -> Platform {
    Platform::this().unwrap()
}

fn folder(s: &Scratch) -> Folder {
    Folder::new(s.path().join(NAME), here())
}

fn parts(server: bool, tools: bool) -> BTreeMap<String, bool> {
    BTreeMap::from([("server".to_owned(), server), ("tools".to_owned(), tools)])
}

fn place(folder: &Folder) -> Place {
    let holds = contents(folder.root(), here()).unwrap().unwrap();
    Place { folder: folder.root().into(), within: false, holds, warnings: vec![], free: 1 << 40 }
}

fn run(folder: &Folder, files: &dyn Files) -> Result<Prepared, Stop> {
    prepare(&place(folder), here(), &parts(true, false), files, Duration::ZERO)
}

fn players(s: &Scratch, at: &str) -> Vec<String> {
    for file in [
        "notes.txt",
        "Other Game/save.dat",
        "{}/holiday.png",
        "{}/GameData/setup.json",
        "{}/GameData/content.tsv",
        "{}/GameData/mine.txt",
        "{}/app2/a",
        "{}/Saves/mine",
    ] {
        s.file(&file.replace("{}", at), b"the player's");
    }
    the_players(s)
}

fn the_players(s: &Scratch) -> Vec<String> {
    let mut files = s.picture();
    files.retain(|f| {
        let path = s.path().join(f);
        path.is_file() && fs::read(path).unwrap() == b"the player's"
    });
    files
}

fn build(s: &Scratch, at: &str) {
    for file in [
        LAUNCHER.to_owned(),
        format!("app/{}", file_name(GAME)),
        "app/fonts/a.ttf".into(),
        "app/of a later version/b/c".into(),
        "update/installed.json".into(),
        "update/lock".into(),
        "update/kept/7/app/a".into(),
        "update/journal".into(),
        "update/of a later version".into(),
    ] {
        s.file(&format!("{at}/{file}"), b"ours");
    }
}

#[test]
fn a_new_install_is_known_before_its_files_are_there() {
    let s = Scratch::new("new");
    let folder = folder(&s);
    let prepared = run(&folder, &Real).unwrap();
    assert_eq!(prepared, Prepared { new: true, flat: false, portable: false });
    assert_eq!(
        s.picture(),
        [
            NAME.into(),
            format!("{NAME}/app"),
            format!("{NAME}/install.json"),
            format!("{NAME}/update"),
            format!("{NAME}/update/lock")
        ]
    );
    let install = Install::load(&folder.install()).unwrap().here().unwrap();
    assert_eq!((install.how(), install.platform()), (Some(SETUP), Some(here())));
    assert_eq!((install.part("server"), install.part("tools")), (Some(true), Some(false)), "every part is said");
    assert!(matches!(place(&folder).holds, Contents::Ours(_)));
    assert!(!run(&folder, &Real).unwrap().new);
}

#[test]
fn an_install_over_an_old_one_takes_the_two_folders_and_nothing_else() {
    let s = Scratch::new("over");
    let folder = folder(&s);
    build(&s, NAME);
    let mut install = Install::new(here(), SETUP);
    install.set_parts(&BTreeMap::from([("tools".into(), true), ("more".into(), true)]));
    let text = String::from_utf8(install.bytes()).unwrap().replacen('{', "{ \"later\": 7,", 1);
    s.file(&format!("{NAME}/install.json"), text);
    let before = players(&s, NAME);
    assert_eq!(before.len(), 8);
    let prepared = run(&folder, &Real).unwrap();
    assert_eq!(prepared, Prepared::default());
    assert_eq!(the_players(&s), before);
    let ours: Vec<String> = s.picture().into_iter().filter(|f| f.contains("/app/") || f.contains("/update/")).collect();
    assert_eq!(ours, [format!("{NAME}/update/lock")]);
    assert!(folder.launcher().is_file(), "the launcher is replaced, never missing");
    let install = Install::load(&folder.install()).unwrap().here().unwrap();
    assert_eq!(
        (install.part("server"), install.part("tools"), install.part("more")),
        (Some(true), Some(false), Some(true))
    );
    assert!(String::from_utf8(install.bytes()).unwrap().contains("\"later\""), "what a later version wrote stays");
}

#[test]
fn a_link_is_removed_and_never_followed() {
    let s = Scratch::new("link");
    let folder = folder(&s);
    build(&s, NAME);
    run(&folder, &Real).unwrap();
    let outside = s.dir("outside");
    s.file("outside/mine", b"the player's");
    s.file("outside/lock", b"the player's");
    for name in ["app", "update"] {
        let path = folder.root().join(name);
        fs::remove_dir_all(&path).unwrap();
        link(&outside, &path);
        run(&folder, &Real).unwrap();
        assert_eq!(look(&path).unwrap(), At::Folder, "a folder of its own again");
        assert_eq!(the_players(&s).len(), 2, "{name}");
    }
    link(&outside, &folder.root().join("app").join("fonts"));
    link(&outside, &folder.update().join("kept"));
    run(&folder, &Real).unwrap();
    link(&outside, &folder.root().join("app").join("fonts"));
    undo(&folder, &Real).unwrap();
    assert_eq!(the_players(&s).len(), 2);
    assert!(!folder.root().exists());
}

#[test]
fn the_files_of_an_old_version_go_last() {
    let s = Scratch::new("flat");
    let folder = folder(&s);
    s.file(&format!("{NAME}/{LAUNCHER}"), b"old");
    let old: Vec<String> = ssx_update::path::flat(here()).map(|(path, _)| format!("{NAME}/{path}")).collect();
    for file in &old {
        s.file(file, b"old");
    }
    let before = players(&s, NAME);
    s.file(&format!("{NAME}/fonts/mine.ttf"), b"the player's");
    assert!(run(&folder, &Real).unwrap().flat);
    assert!(old.iter().all(|file| s.path().join(file).is_file()), "until the new ones are there the old game starts");
    let again = run(&folder, &Real).unwrap();
    assert_eq!(again, Prepared { new: false, flat: true, portable: false });
    s.file(&format!("{NAME}/app/{}", file_name(GAME)), b"new");
    finish(&folder, &Real).unwrap();
    assert!(old.iter().all(|file| !s.path().join(file).exists()));
    assert_eq!(the_players(&s).len(), before.len() + 1, "also one in our old fonts folder");
    assert!(!run(&folder, &Real).unwrap().flat);
}

#[test]
fn old_names_that_are_something_else_stay() {
    let s = Scratch::new("names");
    let folder = folder(&s);
    s.file("outside/OFL.txt", b"the player's");
    s.file(&format!("{NAME}/README.txt/mine"), b"the player's");
    link(&s.path().join("outside"), &folder.root().join("fonts"));
    finish(&folder, &Real).unwrap();
    assert_eq!(the_players(&s).len(), 2);
}

#[test]
fn a_portable_folder_stays_portable() {
    let s = Scratch::new("portable");
    let folder = folder(&s);
    build(&s, NAME);
    s.file(&format!("{NAME}/portable.txt"), b"");
    s.file(&format!("{NAME}/PortableData/settings.json"), b"the player's");
    let prepared = run(&folder, &Real).unwrap();
    assert_eq!(prepared, Prepared { new: false, flat: false, portable: true });
    let install = Install::load(&folder.install()).unwrap().here().unwrap();
    assert_eq!(install.how(), Some(PORTABLE));
    assert_eq!(the_players(&s).len(), 1);
}

#[test]
fn a_new_install_is_taken_back() {
    let s = Scratch::new("undo");
    let folder = folder(&s);
    let around = players(&s, "elsewhere");
    run(&folder, &Real).unwrap();
    build(&s, NAME);
    undo(&folder, &Real).unwrap();
    assert!(!folder.root().exists());
    run(&folder, &Real).unwrap();
    s.file(&format!("{NAME}/{GAME_DATA}/setup.json"), b"the player's");
    undo(&folder, &Real).unwrap();
    assert_eq!(the_players(&s).len(), around.len() + 1);
    let names: Vec<_> = fs::read_dir(folder.root()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [GAME_DATA]);
}

#[test]
fn a_folder_at_work_is_left_alone() {
    struct Runs<'a>(&'a str, Cell<u32>);
    impl Files for Runs<'_> {
        fn runs(&self, path: &Path) -> bool {
            let here = path.ends_with(self.0) && self.1.get() > 0;
            if here {
                self.1.set(self.1.get() - 1);
            }
            here
        }
        fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
            Real.move_new(from, to)
        }
        fn move_over(&self, from: &Path, to: &Path) -> io::Result<()> {
            Real.move_over(from, to)
        }
        fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
            Real.copy_new(from, to)
        }
        fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            Real.write(path, bytes)
        }
        fn remove(&self, path: &Path) -> io::Result<()> {
            Real.remove(path)
        }
        fn make_folder(&self, path: &Path) -> io::Result<()> {
            Real.make_folder(path)
        }
        fn remove_folder(&self, path: &Path) -> io::Result<bool> {
            Real.remove_folder(path)
        }
        fn held(&self, error: &io::Error) -> bool {
            Real.held(error)
        }
    }
    let s = Scratch::new("busy");
    let folder = folder(&s);
    build(&s, NAME);
    let before = s.picture();
    let game = file_name(GAME);
    assert_eq!(run(&folder, &Runs(&game, Cell::new(1))), Err(Stop::Running(vec![game.clone()])));
    assert_eq!(run(&folder, &Runs(LAUNCHER, Cell::new(1))), Err(Stop::Running(vec![LAUNCHER.into()])));
    let lock = Lock::take(&folder).unwrap();
    assert_eq!(run(&folder, &Real), Err(Stop::Busy));
    assert_eq!(s.picture(), before, "no file came or went");
    drop(lock);
    let ends = Runs(&game, Cell::new(2));
    let prepared = prepare(&place(&folder), here(), &parts(true, true), &ends, Duration::from_secs(20));
    assert!(prepared.is_ok(), "{prepared:?}");
}

#[test]
fn a_program_that_runs_is_seen() {
    let s = Scratch::new("runs");
    let folder = folder(&s);
    s.file(&format!("{NAME}/{LAUNCHER}"), b"");
    fs::remove_file(folder.launcher()).unwrap();
    fs::copy(std::env::current_exe().unwrap(), folder.launcher()).unwrap();
    let mut child = std::process::Command::new(folder.launcher())
        .args(["--ignored", "--exact", "install::tests::waits_for_its_input", "--nocapture"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut seen = Vec::new();
    for _ in 0..100 {
        seen = running(&folder, &Real, Duration::ZERO);
        if !seen.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(child.stdin.take());
    child.wait().unwrap();
    assert_eq!(seen, [LAUNCHER]);
    assert_eq!(running(&folder, &Real, Duration::from_secs(5)), Vec::<String>::new());
}

#[test]
#[ignore = "started by a_program_that_runs_is_seen"]
fn waits_for_its_input() {
    let _ = io::stdin().read_line(&mut String::new());
}

#[test]
fn the_launcher_is_moved_to_its_place() {
    let s = Scratch::new("launcher");
    let folder = folder(&s);
    let before = players(&s, NAME);
    s.file(&format!("{NAME}/{LAUNCHER}"), b"old");
    let staged = staged_launcher(&folder);
    assert_eq!(staged, folder.root().join("app").join(format!("{LAUNCHER}.setup")));
    s.file(&format!("{NAME}/app/{LAUNCHER}.setup"), b"new");
    place_launcher(&folder, &Real).unwrap();
    assert_eq!(fs::read(folder.launcher()).unwrap(), b"new");
    assert!(!staged.exists());
    place_launcher(&folder, &Real).unwrap();
    assert_eq!(fs::read(folder.launcher()).unwrap(), b"new");
    fs::remove_file(folder.launcher()).unwrap();
    assert!(matches!(place_launcher(&folder, &Real), Err(Stop::Disk(..))));
    link(&s.path().join("Other Game"), &staged);
    assert!(matches!(place_launcher(&folder, &Real), Err(Stop::Disk(..))));
    assert!(!folder.launcher().exists() && s.path().join("Other Game/save.dat").is_file());
    assert_eq!(the_players(&s), before);
}

#[test]
fn an_install_is_left_for_another_folder() {
    let s = Scratch::new("leave");
    let folder = folder(&s);
    let old: Vec<String> = ssx_update::path::flat(here()).map(|(path, _)| format!("{NAME}/{path}")).collect();
    for file in old.iter().chain([&format!("{NAME}/{LAUNCHER}"), &format!("{NAME}/recomplauncher.json")]) {
        s.file(file, b"old");
    }
    let before = players(&s, NAME);
    leave(&folder, &Real).unwrap();
    assert!(old.iter().all(|file| !s.path().join(file).exists()) && !folder.launcher().exists());
    assert!(folder.root().join("recomplauncher.json").is_file(), "RecompLauncher's own file stays");
    assert_eq!(the_players(&s), before);
    let empty = Folder::new(s.path().join("empty"), here());
    build(&s, "empty");
    leave(&empty, &Real).unwrap();
    assert!(!empty.root().exists());
    let other = Folder::new(s.path().join("Other Game"), here());
    assert!(matches!(leave(&other, &Real), Err(Stop::Disk(..))));
    assert_eq!(the_players(&s), before);
}

#[test]
fn the_launcher_removes_its_own_install_while_it_runs() {
    let s = Scratch::new("own");
    let folder = folder(&s);
    build(&s, NAME);
    let before = players(&s, NAME);
    if here() != Platform::LinuxX64 {
        assert!(matches!(remove_own(&folder, &Real), Err(Stop::Disk(..))));
        return;
    }
    fs::remove_file(folder.launcher()).unwrap();
    fs::copy(std::env::current_exe().unwrap(), folder.launcher()).unwrap();
    let mut child = std::process::Command::new(folder.launcher())
        .args(["--ignored", "--exact", "install::tests::waits_for_its_input", "--nocapture"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if !running(&folder, &Real, Duration::ZERO).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let runs = running(&folder, &Real, Duration::ZERO);
    let removed = remove_own(&folder, &Real);
    drop(child.stdin.take());
    child.wait().unwrap();
    assert_eq!(runs, [LAUNCHER], "the launcher ran while its install was removed");
    removed.unwrap();
    for ours in [folder.launcher(), folder.root().join("app"), folder.update(), folder.install()] {
        assert!(fs::symlink_metadata(&ours).is_err(), "{}", ours.display());
    }
    assert_eq!(the_players(&s), before);
}

#[test]
fn inno_s_temporary_name_is_this_one_exactly() {
    for name in ["is-0123456789.tmp", "is-ABCDEFGHIJ.tmp", "is-Z0Y1X2W3V4.tmp"] {
        assert!(is_inno_temporary(name.as_ref()), "{name}");
    }
    for name in [
        "is-abcdefghij.tmp",
        "is-ABCDEFGHI.tmp",
        "is-ABCDEFGHIJK.tmp",
        "IS-ABCDEFGHIJ.tmp",
        "is-ABCDEFGHIJ.TMP",
        "is-ABCDEFGHIJ.tmp.exe",
        "is-ABCDEFGHI_.tmp",
        "is-ABCDEFGHIÄ.tmp",
        " is-ABCDEFGHIJ.tmp",
        "is-ABCDEFGHIJ.tmp ",
        "is-ABCDEFGHIJ-uninstall.tmp",
        "is-.tmp",
        "",
    ] {
        assert!(!is_inno_temporary(name.as_ref()), "{name:?}");
    }
}

#[test]
fn inno_s_leftovers_at_the_root_go_and_nothing_else() {
    let s = Scratch::new("inno");
    let folder = folder(&s);
    build(&s, NAME);
    let left = ["is-0123456789.tmp", "is-QWERTYUIOP.tmp"];
    for name in left {
        s.file(&format!("{NAME}/{name}"), b"part of an uninstaller");
    }
    for name in ["is-abcdefghij.tmp", "is-ABCDEFGHIJK.tmp", "IS-ZXCVBNMASD.tmp", "is-POIUYTREWQ.TMP"] {
        s.file(&format!("{NAME}/{name}"), b"the player's");
    }
    s.file(&format!("{NAME}/is-F0LDER0000.tmp/inside"), b"the player's");
    s.file(&format!("{NAME}/GameData/is-ABCDEFGHIJ.tmp"), b"the player's");
    s.file(&format!("{NAME}/Saves/is-ABCDEFGHIJ.tmp"), b"the player's");
    s.file("outside/is-ABCDEFGHIJ.tmp", b"the player's");
    link(&s.path().join("outside"), &folder.root().join("is-L1NK000000.tmp"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(s.path().join("outside/is-ABCDEFGHIJ.tmp"), folder.root().join("is-L1NKF1LE00.tmp"))
        .unwrap();
    let before = the_players(&s);
    assert_eq!(before.len(), 8 + usize::from(cfg!(unix)));
    let picture = s.picture();
    run(&folder, &Real).unwrap();
    assert_eq!(the_players(&s), before);
    let gone: Vec<String> = picture.into_iter().filter(|path| !s.picture().contains(path)).collect();
    let app_and_update = |path: &String| path.contains("/app/") || path.contains("/update/");
    let gone: Vec<&String> = gone.iter().filter(|path| !app_and_update(path)).collect();
    assert_eq!(gone, left.map(|name| format!("{NAME}/{name}")).iter().collect::<Vec<_>>());
    for link in ["is-L1NK000000.tmp", "is-L1NKF1LE00.tmp"].map(|name| folder.root().join(name)) {
        assert!(cfg!(windows) && link.ends_with("is-L1NKF1LE00.tmp") || fs::symlink_metadata(&link).is_ok());
    }
    let other = Scratch::new("inno-other");
    other.file(&format!("{NAME}/is-0123456789.tmp"), b"the player's");
    let folder = Folder::new(other.path().join(NAME), here());
    run(&folder, &Real).unwrap();
    assert!(folder.root().join("is-0123456789.tmp").is_file());
}
