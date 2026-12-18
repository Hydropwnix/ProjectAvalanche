use super::*;
use crate::disk::{Files, Real};
use crate::journal::{Before, Change};
use crate::stage::New;
use crate::testkit::disk::{Failing, Scratch, Unsynced, When};
use crate::testkit::tree::{Build, Entry, Store, picture, quick, write};
use crate::types::{Channel, Platform};

const LAUNCHER: &str = "project-avalanche";

fn old_files() -> Vec<Entry<'static>> {
    vec![
        (LAUNCHER, b"#!/bin/sh\n# launcher 216\n", "core"),
        ("app/avalanche-game", b"#!/bin/sh\n# game 216\n", "core"),
        ("app/same.txt", b"the same", "core"),
        ("app/fonts/a.ttf", b"font a", "core"),
        ("app/old/deep/gone.txt", b"gone", "core"),
        ("app/becomes", b"a file", "core"),
        ("app/Case.txt", b"case", "core"),
        ("app/avalanche-server", b"#!/bin/sh\n# server 216\n", "server"),
    ]
}

fn new_files() -> Vec<Entry<'static>> {
    vec![
        (LAUNCHER, b"#!/bin/sh\n# launcher 217\n", "core"),
        ("app/avalanche-game", b"#!/bin/sh\n# game 217\n", "core"),
        ("app/same.txt", b"the same", "core"),
        ("app/fonts/a.ttf", b"font a, second version", "core"),
        ("app/fonts/b.ttf", b"font b", "core"),
        ("app/becomes/a.txt", b"a folder", "core"),
        ("app/case.txt", b"case", "core"),
        ("app/new/deep/come.txt", b"come", "core"),
        ("app/avalanche-server", b"#!/bin/sh\n# server 217\n", "server"),
    ]
}

struct Case {
    _scratch: Scratch,
    folder: Folder,
    change: Change,
}

impl Case {
    fn again(&self) -> Self {
        let scratch = Scratch::new("again");
        copy(self.folder.root(), scratch.path());
        let folder = Folder::new(scratch.path(), self.folder.platform());
        Self { _scratch: scratch, folder, change: self.change.clone() }
    }
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            std::fs::create_dir(&to).unwrap();
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

struct Scene {
    name: &'static str,
    old: Option<Build>,
    new: Build,
    channels: (Channel, Channel),
    also: Vec<(&'static str, &'static [u8])>,
    server: bool,
}

impl Scene {
    fn set(&self) -> Case {
        let scratch = Scratch::new(self.name);
        let folder = Folder::new(scratch.path(), Platform::LinuxX64);
        let (from, to) = self.channels;
        if let Some(old) = &self.old {
            old.install(&folder, from);
        } else {
            write(&folder.launcher(), b"launcher 0.4.4", true);
        }
        for (path, bytes) in &self.also {
            write(&folder.root().join(path), bytes, !path.contains('.'));
        }
        write(&folder.kept().join("215").join("list.json"), b"{}", false);
        write(&folder.objects().join("x.zst.part"), b"x", false);
        let wanted = |part: &crate::list::Part| part.id == "server" && self.server;
        let plan = self.new.plan_from(&folder, self.old.as_ref(), &wanted).expect("a plan");
        let hash = self.old.as_ref().map(Build::hash);
        let before = Before { list: hash, channel: hash.map(|_| from), of: hash.map(|hash| hash.to_string()) };
        let store = Store::new(&folder, vec![&self.new]);
        let work = Work { folder: &folder, disk: quick(&Real) };
        let new = New { list: &self.new.list, bytes: &self.new.bytes, channel: Some(to) };
        let change = work.stage(&plan, new, before, &store).expect("staged");
        Case { _scratch: scratch, folder, change }
    }
}

fn scenes() -> Vec<Scene> {
    let old = || Some(Build::new("0.5.0", 216, &old_files()));
    let new = || Build::new("0.5.0", 217, &new_files());
    let channels = (Channel::Release, Channel::Release);
    vec![
        Scene {
            name: "update",
            old: old(),
            new: new(),
            channels,
            also: vec![("app/mine.txt", b"a player's")],
            server: true,
        },
        Scene {
            name: "in-the-way",
            old: old(),
            new: new(),
            channels,
            also: vec![("app/fonts/b.ttf", b"my font"), ("app/new", b"my file")],
            server: true,
        },
        Scene { name: "part", old: old(), new: new(), channels, also: Vec::new(), server: false },
        Scene {
            name: "back-from-dev",
            old: Some(Build::new("0.6.0-dev", 230, &new_files())),
            new: Build::new("0.5.0", 216, &old_files()),
            channels: (Channel::Dev, Channel::Release),
            also: Vec::new(),
            server: true,
        },
        Scene {
            name: "repair",
            old: old(),
            new: Build::new("0.5.0", 216, &old_files()),
            channels,
            also: vec![("app/avalanche-game", b"damaged"), ("app/becomes", b"damaged too")],
            server: true,
        },
        Scene {
            name: "repair-launcher",
            old: old(),
            new: Build::new("0.5.0", 216, &old_files()),
            channels,
            also: vec![(LAUNCHER, b"#!/bin/sh\n# damaged\n")],
            server: true,
        },
        Scene {
            name: "flat",
            old: None,
            new: new(),
            channels,
            also: vec![
                ("avalanche-game", b"game 0.4.4"),
                ("avalanche-server", b"server 0.4.4"),
                ("fonts/NotoSans-Regular.ttf", b"noto"),
                ("README.txt", b"read me"),
                ("portable.txt", b""),
                ("recomplauncher.json", b"{}"),
            ],
            server: true,
        },
    ]
}

fn settled(case: &Case, first: &BTreeMap<String, String>, last: &BTreeMap<String, String>, at: &str) -> bool {
    let after = picture(&case.folder);
    assert_eq!(look(&case.folder.journal()).unwrap(), Found::Nothing, "{at}: the journal stays");
    if after == *last {
        assert_eq!(look(&case.folder.stage()).unwrap(), Found::Nothing, "{at}: the stage stays");
        return true;
    }
    assert_eq!(after, *first, "{at}: neither build");
    false
}

fn whole(case: &Case) -> [Hash; 2] {
    let launcher = case.change.launcher;
    let now = hash(&case.folder.launcher()).unwrap().unwrap();
    launcher.map_or([now, now], |l| [l.old, l.new])
}

fn cuts(scene: &Scene) -> (usize, usize) {
    let set = scene.set();
    let case = set.again();
    let first = picture(&case.folder);
    let counting = Failing::default().watching(case.folder.launcher(), whole(&case));
    assert_eq!(Work { folder: &case.folder, disk: quick(&counting) }.perform(&case.change).unwrap(), None);
    let last = picture(&case.folder);
    assert!(settled(&case, &first, &last, "uncut") && first != last, "{}", scene.name);
    let (mut undone, mut finished) = (0, 0);
    for at in 0..counting.count() {
        for when in When::ALL {
            let place = format!("{}: cut {when:?} {at}", scene.name);
            let case = set.again();
            let disk = Failing::cut_at(at, when).watching(case.folder.launcher(), whole(&case));
            let _ = Work { folder: &case.folder, disk: quick(&disk) }.perform(&case.change);
            assert!(disk.was_cut(), "{place}");
            let started = hash(&case.folder.launcher()).unwrap();
            let mut again = 0;
            loop {
                let disk = Failing::cut_at(again, when).watching(case.folder.launcher(), whole(&case));
                let recovered = Work { folder: &case.folder, disk: quick(&disk) }.recover();
                assert_eq!(
                    hash(&case.folder.launcher()).unwrap(),
                    started,
                    "{place}: a recovery replaced the launcher"
                );
                if !disk.was_cut() {
                    assert!(!matches!(recovered.unwrap(), Recovered::SetAside), "{place}");
                    break;
                }
                again += 1;
            }
            let new = settled(&case, &first, &last, &place);
            let says = case.change.launcher.map(|l| started == Some(l.new));
            assert!(says.is_none_or(|says| says == new), "{place}: the launcher of the other build");
            if new {
                finished += 1;
                continue;
            }
            undone += 1;
            let work = Work { folder: &case.folder, disk: quick(&Unsynced) };
            let change = work.staged_change().unwrap_or_else(|| panic!("{place}: nothing staged"));
            assert_eq!(change, case.change);
            work.perform(&change).unwrap_or_else(|e| panic!("{place}: {e}"));
            assert!(settled(&case, &first, &last, &place), "{place}: the second try");
        }
    }
    assert!(undone > 0 && finished > 0, "{}", scene.name);
    (undone, finished)
}

#[test]
fn an_error_of_the_disk_mixes_no_builds() {
    for scene in scenes() {
        let set = scene.set();
        let case = set.again();
        let first = picture(&case.folder);
        let counting = Failing::default();
        perform(&case, &counting).unwrap();
        let last = picture(&case.folder);
        let (mut undone, mut finished) = (0, 0);
        for (at, done) in (0..counting.count()).flat_map(|at| [(at, false), (at, true)]) {
            let place = format!("{}: error at {at}, done {done}", scene.name);
            let case = set.again();
            let disk = Failing::failing_at(at, done).watching(case.folder.launcher(), whole(&case));
            let performed = perform(&case, &disk);
            let recovered = recover(&case).unwrap_or_else(|e| panic!("{place}: {e}"));
            assert!(!matches!(recovered, Recovered::SetAside), "{place}");
            let launcher = hash(&case.folder.launcher()).unwrap();
            let after = picture(&case.folder);
            let new = after == last;
            assert!(new || after == first, "{place}: neither build ({performed:?}, {recovered:?})");
            let says = case.change.launcher.map(|l| launcher == Some(l.new));
            assert!(says.is_none_or(|says| says == new), "{place}: the launcher of the other build");
            assert!(new || performed.is_err(), "{place}: undone, and nobody is told");
            *(if new { &mut finished } else { &mut undone }) += 1;
        }
        assert!(undone > 0 && finished > 0, "{}", scene.name);
        println!("{}: {undone} undone, {finished} finished", scene.name);
    }
}

macro_rules! cut_everywhere {
    ($($name:ident: $scene:literal,)*) => {$(
        #[test]
        fn $name() {
            let scene = scenes().into_iter().find(|s| s.name == $scene).unwrap();
            let (undone, finished) = cuts(&scene);
            println!("{}: {} cuts, {undone} undone, {finished} finished", scene.name, undone + finished);
        }
    )*};
}

cut_everywhere! {
    an_update_cut_everywhere: "update",
    an_update_over_a_players_files_cut_everywhere: "in-the-way",
    a_part_removed_cut_everywhere: "part",
    a_way_back_cut_everywhere: "back-from-dev",
    a_repair_cut_everywhere: "repair",
    a_launchers_repair_cut_everywhere: "repair-launcher",
    a_flat_folder_cut_everywhere: "flat",
}

fn scene(name: &str) -> Scene {
    scenes().into_iter().find(|s| s.name == name).unwrap()
}

fn perform(case: &Case, disk: &dyn Files) -> Result<Option<String>, Error> {
    Work { folder: &case.folder, disk: quick(disk) }.perform(&case.change)
}

fn recover(case: &Case) -> Result<Recovered, Error> {
    Work { folder: &case.folder, disk: quick(&Unsynced) }.recover()
}

fn cut(case: &Case, at: usize) {
    let disk = Failing::cut_at(at, When::After);
    let _ = perform(case, &disk);
    assert!(disk.was_cut());
}

#[test]
fn the_kept_build_is_the_way_back() {
    let case = scene("update").set();
    perform(&case, &Real).unwrap();
    let work = Work { folder: &case.folder, disk: quick(&Real) };
    let (folder, kept) = work.kept(&case.change.after.list).unwrap();
    assert_eq!((folder, kept.id.build), (case.folder.kept().join("216"), 216));
    assert_eq!(kept.channel, Some(Channel::Release));
    assert_eq!(work.kept(&Hash::of(b"another")), None, "another list is installed now");
    assert_eq!(work.kept_folders(|_| true).len(), 1, "the build before that is gone");
    let (old, new) = (Build::new("0.5.0", 216, &old_files()), Build::new("0.5.0", 217, &new_files()));
    let kept = case.folder.kept().join("216");
    let builds = crate::plan::Builds {
        folder: &case.folder,
        new: &old.list,
        old: Some(&new.list),
        kept: Some((&old.list, &kept)),
        other: None,
        wanted: &|_| true,
    };
    let plan = crate::plan::plan(builds).unwrap();
    assert_eq!((plan.download(), plan.keep), (0, Keep::Build(217)));
    let store = Store::new(&case.folder, Vec::new());
    let before = Before { list: Some(new.hash()), channel: None, of: None };
    let to = New { list: &old.list, bytes: &old.bytes, channel: Some(Channel::Release) };
    let change = work.stage(&plan, to, before, &store).unwrap();
    work.perform(&change).unwrap();
    assert_eq!(hash(&case.folder.installed()).unwrap(), Some(old.hash()));
    assert_eq!(work.kept(&old.hash()).unwrap().1.id.build, 217);
    let again = old.plan_from(&case.folder, Some(&old), &|_| true).unwrap();
    assert!(again.nothing(), "{again:?}");
}

#[test]
fn a_repair_keeps_the_kept_build() {
    let case = scene("update").set();
    perform(&case, &Real).unwrap();
    let new = Build::new("0.5.0", 217, &new_files());
    write(&case.folder.root().join("app/same.txt"), b"damaged", false);
    let work = Work { folder: &case.folder, disk: quick(&Real) };
    let plan = new.plan_from(&case.folder, Some(&new), &|_| true).unwrap();
    assert_eq!((plan.comes.len(), plan.leaves.len(), plan.keep), (1, 1, Keep::Repair));
    let before = Before { list: Some(new.hash()), channel: Some(Channel::Release), of: Some(new.hash().to_string()) };
    let to = New { list: &new.list, bytes: &new.bytes, channel: Some(Channel::Release) };
    let change = work.stage(&plan, to, before, &Store::new(&case.folder, vec![&new])).unwrap();
    work.perform(&change).unwrap();
    assert_eq!(work.kept(&new.hash()).unwrap().1.id.build, 216);
    assert_eq!(work.kept_folders(|_| true).len(), 1);
}

#[test]
fn a_running_program_stops_the_change_before_it_begins() {
    for running in ["app/avalanche-game", "app/avalanche-server"] {
        let case = scene("update").set();
        let first = picture(&case.folder);
        let disk = Failing::default().running(case.folder.root().join(running));
        assert!(matches!(perform(&case, &disk), Err(Error::Runs(program)) if program == running));
        assert_eq!(picture(&case.folder), first);
        assert_eq!(look(&case.folder.journal()).unwrap(), Found::Nothing);
        perform(&case, &Real).unwrap();
    }
    let case = scene("update").set();
    let game = case.folder.root().join("app/avalanche-game");
    std::fs::copy("/bin/sleep", &game).unwrap();
    let mut sleeping = std::process::Command::new(&game).arg("30").spawn().unwrap();
    assert!(Real.runs(&game));
    sleeping.kill().unwrap();
    sleeping.wait().unwrap();
    assert!(!Real.runs(&game) && !Real.runs(&case.folder.root().join("app/nothing")));
}

#[test]
fn windows_rules_hold() {
    let case = scene("update").set();
    let first = picture(&case.folder);
    let disk = Failing::default().running(case.folder.launcher()).watching(case.folder.launcher(), whole(&case));
    assert!(matches!(perform(&case, &disk), Err(Error::Disk(_))));
    assert_eq!(picture(&case.folder), first);
    perform(&case, &Real).unwrap();
    let case = scene("update").set();
    let game = case.folder.stage().join("app/avalanche-game");
    assert_eq!(perform(&case, &Failing::default().holding(game, 5)).unwrap(), None);
    let case = scene("update").set();
    let held = Failing::default().holding(case.folder.root().join("app/avalanche-game"), u32::MAX);
    assert!(perform(&case, &held).unwrap_err().to_string().contains("held"));
    assert_eq!(picture(&case.folder), first);
    let case = scene("update").set();
    let old = case.folder.kept().join("215").join("list.json");
    let note = perform(&case, &Failing::default().holding(old.clone(), u32::MAX)).unwrap().unwrap();
    assert!(note.contains("held"), "{note}");
    assert_eq!(look(&case.folder.journal()).unwrap(), Found::Nothing);
    assert_eq!(look(&old).unwrap(), Found::File(2));
}

fn operation_that_changes(scene: &Scene, path: &str) -> usize {
    let set = scene.set();
    let first = hash(&set.folder.root().join(path)).unwrap();
    (0..)
        .find(|at| {
            let case = set.again();
            cut(&case, *at);
            hash(&case.folder.root().join(path)).unwrap() != first
        })
        .unwrap()
}

#[test]
fn a_folder_somebody_else_wrote_is_taken_as_it_is() {
    let scene = scene("update");
    let middle = operation_that_changes(&scene, "app/avalanche-game") + 3;
    let case = scene.set();
    cut(&case, middle);
    let archive =
        Build::new("0.5.1", 220, &[(LAUNCHER, b"launcher 220", "core"), ("app/avalanche-game", b"game 220", "core")]);
    archive.unpack(case.folder.root());
    assert_eq!(recover(&case).unwrap(), Recovered::SetAside);
    assert_eq!(look(&case.folder.journal()).unwrap(), Found::Nothing);
    assert_eq!(look(&case.folder.installed()).unwrap(), Found::Nothing, "the list of neither");
    assert_eq!(hash(&case.folder.root().join("app/avalanche-game")).unwrap(), Some(Hash::of(b"game 220")));
    assert_eq!(recover(&case).unwrap(), Recovered::Nothing);
    let case = scene.set();
    cut(&case, middle);
    archive.unpack(case.folder.root());
    write(&case.folder.installed(), &archive.bytes, false);
    assert_eq!(recover(&case).unwrap(), Recovered::SetAside);
    assert_eq!(hash(&case.folder.installed()).unwrap(), Some(archive.hash()));
    let case = scene.set();
    let first = picture(&case.folder);
    cut(&case, middle);
    scene.old.as_ref().unwrap().unpack(case.folder.root());
    assert_eq!(recover(&case).unwrap(), Recovered::Undone);
    assert_eq!(picture(&case.folder), first);
    let case = scene.set();
    cut(&case, middle);
    write(&case.folder.root().join("app/avalanche-game"), b"other", true);
    assert_eq!(recover(&case).unwrap(), Recovered::SetAside);
    let case = scene.set();
    cut(&case, middle);
    write(&case.folder.installed(), b"{}", false);
    assert_eq!(recover(&case).unwrap(), Recovered::SetAside);
}

#[test]
fn a_journal_that_is_none_stops_nothing() {
    let case = scene("update").set();
    let first = picture(&case.folder);
    for damaged in [&b""[..], b"{", b"{\"format\":1}", b"\0\0\0\0", b"{\"format\":1,\"format\":1}"] {
        write(&case.folder.journal(), damaged, false);
        let list = std::fs::read(case.folder.installed()).unwrap();
        assert_eq!(recover(&case).unwrap(), Recovered::SetAside);
        assert_eq!(look(&case.folder.journal()).unwrap(), Found::Nothing);
        write(&case.folder.installed(), &list, false);
    }
    assert_eq!(picture(&case.folder), first);
    write(&case.folder.journal(), b"{\"format\":2,\"more\":null}", false);
    assert!(matches!(recover(&case), Err(Error::Newer(_))));
    assert_eq!(look(&case.folder.journal()).unwrap(), Found::File(24));
    let other =
        Change { platform: Platform::WindowsX64, launcher: None, leaves: vec![], comes: vec![], ..case.change.clone() };
    write(&case.folder.journal(), &other.bytes(), false);
    assert!(matches!(recover(&case), Err(Error::OtherSystem(Platform::WindowsX64))));
}

#[test]
fn a_change_fits_the_folder_it_was_prepared_for() {
    let says = |spoil: &dyn Fn(&Folder)| {
        let case = scene("update").set();
        spoil(&case.folder);
        let first = picture(&case.folder);
        let why = perform(&case, &Real).unwrap_err();
        assert_eq!(picture(&case.folder), first);
        assert_eq!(look(&case.folder.journal()).unwrap(), Found::Nothing);
        why
    };
    let changed = |path: &'static str, bytes: &'static [u8]| {
        let why = says(&|folder: &Folder| write(&folder.root().join(path), bytes, true));
        assert!(matches!(why, Error::Changed(_)), "{path}: {why}");
    };
    changed("app/avalanche-game", b"another game");
    changed("app/fonts/b.ttf", b"a file that was not there");
    changed(LAUNCHER, b"another launcher");
    changed("update/installed.json", b"{}");
    changed("update/stage/list.json", b"{}");
    changed("update/stage/app/avalanche-game", b"another staged game");
    changed("update/stage/project-avalanche", b"another staged launcher");
    let gone = says(&|folder| std::fs::remove_file(folder.stage().join("app/new/deep/come.txt")).unwrap());
    assert!(matches!(gone, Error::Changed(_)));
    #[cfg(unix)]
    {
        let link = says(&|folder| {
            let fonts = folder.root().join("app/fonts");
            std::fs::rename(&fonts, folder.root().join("elsewhere")).unwrap();
            std::os::unix::fs::symlink(folder.root().join("elsewhere"), &fonts).unwrap();
        });
        assert!(matches!(link, Error::Blocked(path) if path.ends_with("app/fonts")));
        let no_program =
            says(&|folder| write(&folder.stage().join("app/avalanche-game"), b"#!/bin/sh\n# game 217\n", false));
        assert!(matches!(no_program, Error::Changed(_)));
    }
}
