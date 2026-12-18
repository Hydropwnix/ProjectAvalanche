use super::*;
use crate::testkit::disk::Scratch;
use crate::testkit::tree::{Build, write};
use crate::types::Channel;
use crate::types::Platform;

const LAUNCHER: &str = "project-avalanche";

fn folder(name: &str) -> (Scratch, Folder) {
    let scratch = Scratch::new(name);
    let folder = Folder::new(scratch.path(), Platform::LinuxX64);
    (scratch, folder)
}

fn paths(files: &[Moves]) -> Vec<&str> {
    files.iter().map(|m| m.path.as_str()).collect()
}

fn all(_: &Part) -> bool {
    true
}

fn old() -> Build {
    let files = [
        (LAUNCHER, &b"launcher"[..], "core"),
        ("app/game", b"game 216", "core"),
        ("app/a.txt", b"a", "core"),
        ("app/server", b"server", "server"),
    ];
    Build::new("0.5.0", 216, &files)
}

#[test]
fn only_what_differs_comes() {
    let (_scratch, folder) = folder("differs");
    old().install(&folder, Channel::Release);
    let new = Build::new(
        "0.5.0",
        217,
        &[
            (LAUNCHER, b"launcher", "core"),
            ("app/game", b"game 217", "core"),
            ("app/b.txt", b"a", "core"),
            ("app/c/1.txt", b"new", "core"),
            ("app/c/2.txt", b"new", "core"),
            ("app/server", b"server", "server"),
        ],
    );
    let plan = new.plan_from(&folder, Some(&old()), &all).unwrap();
    assert_eq!((plan.keep, plan.stays, plan.launcher.is_none()), (Keep::Build(216), 1, true));
    assert_eq!(paths(&plan.leaves), ["app/game", "app/a.txt"]);
    let from: Vec<_> = plan.comes.iter().map(|c| (c.file.path.as_str(), matches!(c.from, From::Here(_)))).collect();
    assert_eq!(from, [("app/game", false), ("app/b.txt", true), ("app/c/1.txt", false), ("app/c/2.txt", false)]);
    assert_eq!(plan.objects().len(), 2, "one object for both");
    assert_eq!(plan.download(), plan.objects().iter().map(|o| o.size).sum::<u64>());
    assert!(plan.space(&folder) > 64_000_000);
    let plan = new.plan_from(&folder, Some(&old()), &|_| false).unwrap();
    assert_eq!(paths(&plan.leaves), ["app/game", "app/a.txt", "app/server"]);
    assert!(old().plan_from(&folder, Some(&old()), &all).unwrap().nothing());
}

#[test]
fn a_repair_brings_what_is_missing_or_wrong() {
    let (_scratch, folder) = folder("repair");
    old().install(&folder, Channel::Release);
    std::fs::remove_file(folder.root().join("app/a.txt")).unwrap();
    write(&folder.root().join("app/server"), b"damaged", true);
    write(&folder.root().join("app/game"), b"game 216", false);
    let plan = old().plan_from(&folder, Some(&old()), &all).unwrap();
    assert_eq!(plan.keep, Keep::Repair);
    let comes: Vec<_> = plan.comes.iter().map(|c| c.file.path.as_str()).collect();
    if cfg!(unix) {
        assert_eq!(comes, ["app/game", "app/a.txt", "app/server"]);
        assert_eq!(plan.comes[0].from, From::Here(folder.root().join("app/game")), "only its permission is gone");
        assert_eq!(paths(&plan.leaves), ["app/game", "app/server"]);
    } else {
        assert_eq!(comes, ["app/a.txt", "app/server"]);
    }
}

#[test]
fn a_name_in_another_case_comes_again() {
    let (_scratch, folder) = folder("case");
    old().install(&folder, Channel::Release);
    let files = [(LAUNCHER, &b"launcher"[..], "core"), ("app/Game", b"game 216", "core"), ("app/A.txt", b"a", "core")];
    let plan = Build::new("0.5.0", 217, &files).plan_from(&folder, Some(&old()), &all).unwrap();
    assert_eq!((plan.download(), plan.stays), (0, 0), "copied from the old names");
    assert_eq!(paths(&plan.leaves), ["app/game", "app/a.txt", "app/server"]);
    write(&folder.root().join("app/Game"), b"game 216", true);
    write(&folder.root().join("app/A.txt"), b"a", false);
    assert_eq!(Build::new("0.5.0", 217, &files).plan_from(&folder, Some(&old()), &all).unwrap().stays, 0);
}

#[test]
fn a_flat_folder_is_converted() {
    let (_scratch, folder) = folder("flat");
    for (path, bytes) in [
        (LAUNCHER, &b"launcher"[..]),
        ("avalanche-game", b"game"),
        ("fonts/OFL.txt", b"licence"),
        ("README.txt", b"read me"),
        ("portable.txt", b""),
        ("my notes.txt", b"mine"),
    ] {
        write(&folder.root().join(path), bytes, !path.contains('.'));
    }
    let files = [
        (LAUNCHER, &b"launcher"[..], "core"),
        ("app/avalanche-game", b"game", "core"),
        ("app/fonts/OFL.txt", b"licence", "core"),
        ("app/README.txt", b"another", "core"),
    ];
    let plan = Build::new("0.5.0", 217, &files).plan_from(&folder, None, &all).unwrap();
    assert_eq!((plan.keep, plan.launcher.is_none()), (Keep::Unlisted, true));
    assert_eq!(paths(&plan.leaves), ["avalanche-game", "README.txt", "fonts/OFL.txt"]);
    assert!(plan.leaves[0].program && !plan.leaves[1].program);
    let here: Vec<_> = plan.comes.iter().map(|c| matches!(c.from, From::Here(_))).collect();
    assert_eq!(here, [true, true, false], "what did not change is not downloaded");
}

#[test]
fn what_stands_in_the_way_leaves_or_stops() {
    let (_scratch, folder) = folder("way");
    old().install(&folder, Channel::Release);
    let root = folder.root();
    let files =
        [(LAUNCHER, &b"launcher"[..], "core"), ("app/new/deep.txt", b"deep", "core"), ("app/x.txt", b"x", "core")];
    let new = Build::new("0.5.0", 217, &files);
    let plan = || new.plan_from(&folder, Some(&old()), &all);
    write(&root.join("app/new"), b"mine", false);
    write(&root.join("app/x.txt"), b"mine too", false);
    let others = plan().unwrap().others;
    assert_eq!(others.iter().map(FilePath::as_str).collect::<Vec<_>>(), ["app/new", "app/x.txt"]);
    std::fs::remove_file(root.join("app/x.txt")).unwrap();
    write(&root.join("app/x.txt/mine"), b"", false);
    assert!(matches!(plan(), Err(Error::Blocked(path)) if path.ends_with("x.txt")));
    let with = [(LAUNCHER, &b"launcher"[..], "core"), ("app/x.txt/mine", b"", "core")];
    let with = Build::new("0.5.0", 215, &with);
    assert!(new.plan_from(&folder, Some(&with), &all).is_ok());
    std::fs::remove_dir_all(root.join("app/x.txt")).unwrap();
    assert!(plan().is_ok());
    std::fs::rename(folder.launcher(), root.join("renamed")).unwrap();
    assert!(matches!(plan(), Err(Error::Refused(why)) if why.contains(LAUNCHER)));
    std::fs::rename(root.join("renamed"), folder.launcher()).unwrap();
    std::fs::remove_dir_all(root.join("app")).unwrap();
    write(&root.join("app"), b"", false);
    assert!(matches!(plan(), Err(Error::Blocked(_))));
    #[cfg(unix)]
    {
        std::fs::remove_file(root.join("app")).unwrap();
        std::fs::create_dir(root.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("app")).unwrap();
        assert!(matches!(plan(), Err(Error::Blocked(path)) if path.ends_with("app")));
    }
}

#[test]
fn a_new_folder_takes_the_files_of_another_install() {
    let (_scratch, into) = folder("other-into");
    let (_listed, listed) = folder("other-listed");
    let (_flat, flat) = folder("other-flat");
    let build = old();
    build.install(&listed, Channel::Release);
    for (path, bytes) in [(LAUNCHER, &b"launcher"[..]), ("avalanche-game", b"game 216"), ("README.txt", b"changed")] {
        write(&flat.root().join(path), bytes, !path.contains('.'));
    }
    let files = [
        (LAUNCHER, &b"launcher"[..], "core"),
        ("app/avalanche-game", b"game 216", "core"),
        ("app/README.txt", b"read me", "core"),
    ];
    let flat_build = Build::new("0.5.0", 216, &files);
    write(&into.launcher(), b"launcher", true);
    let from = |build: &Build, other: &Folder| {
        plan(Builds { folder: &into, new: &build.list, old: None, kept: None, other: Some(other), wanted: &all })
    };
    let plan = from(&build, &listed).unwrap();
    let came: Vec<_> = plan.comes.iter().map(|c| (c.file.path.as_str(), c.from.clone())).collect();
    assert_eq!(
        came,
        [
            ("app/game", From::Here(listed.root().join("app/game"))),
            ("app/a.txt", From::Here(listed.root().join("app/a.txt"))),
            ("app/server", From::Here(listed.root().join("app/server"))),
        ]
    );
    assert_eq!((plan.keep, plan.launcher.is_none(), plan.leaves.len()), (Keep::Unlisted, true, 0));
    let plan = from(&flat_build, &flat).unwrap();
    let came: Vec<_> = plan.comes.iter().map(|c| (c.file.path.as_str(), c.from.clone())).collect();
    let readme = flat_build.list.files.iter().find(|f| f.path.as_str() == "app/README.txt").unwrap();
    assert_eq!(came[0], ("app/avalanche-game", From::Here(flat.root().join("avalanche-game"))));
    assert_eq!(came[1], ("app/README.txt", From::Get(readme.whole.clone())));
    assert!(plan.leaves.is_empty() && plan.others.is_empty());
}
