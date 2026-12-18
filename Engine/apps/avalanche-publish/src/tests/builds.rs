use super::*;
use crate::duties;
use crate::package::{CORE, Packaged, SERVER, TOOLS};

#[test]
fn the_same_input_gives_the_same_bytes() {
    let world = World::new();
    world.build("0.5.0", 216, &[]);
    world.publish(Channel::Candidate, 216);
    let once = names(&world.build("0.5.0", 217, &[216]));
    let lists = world.lists(217);
    std::fs::remove_dir_all(world.storage(217)).unwrap();
    for platform in Platform::ALL {
        std::fs::remove_dir_all(world.path(&format!("package-217-{}", platform.name()))).unwrap();
    }
    assert_eq!(names(&world.build_with("0.5.0", 217, &[216], &[], 1).unwrap()), once);
    let list = &lists[1].list;
    assert_eq!((list.platform, list.commit.as_deref()), (Platform::LinuxX64, Some(COMMIT)));
    assert_eq!(list.protocol, Some(ssx_net_proto::PROTOCOL_VERSION.into()));
    assert_eq!(list.files[0].path.as_str(), "project-avalanche");
    let of = |path: &str| list.files.iter().find(|f| f.path.as_str() == path).unwrap();
    for (path, part, program, check) in [
        ("project-avalanche", CORE, true, true),
        ("app/avalanche-game", CORE, true, true),
        ("app/avalanche-movie", CORE, true, true),
        ("app/avalanche-server", SERVER, true, true),
        ("app/ssx-assets", TOOLS, true, false),
        ("app/THIRD_PARTY_NOTICES-server.txt", SERVER, false, false),
        ("app/fonts/OFL.txt", CORE, false, false),
    ] {
        let file = of(path);
        assert_eq!((&*file.part, file.program, file.check), (part, program, check), "{path}");
        assert_eq!(file.patches.len(), usize::from(path.contains("/avalanche-") || path.contains("ssx-")), "{path}");
    }
    assert!(!list.files.iter().any(|f| f.path.as_str().contains("recomplauncher")));
    assert!(list.parts.iter().all(|part| part.required == (part.id == CORE)));
    for formats in list.data.values() {
        assert!(formats.reads_from == 1 && formats.writes == formats.reads_to);
    }
    assert!(lists.iter().all(|listed| listed.data.iter().any(|name| name == "update")));
    let stored = once.iter().filter(|name| name.ends_with(".zst")).count();
    assert_eq!(stored, 2 * 8 + 3);
}

#[test]
fn a_package_that_is_wrong_is_refused() {
    let world = World::new();
    let n = std::cell::Cell::new(300);
    let read = |platform: Platform, change: &dyn Fn(&Path)| -> anyhow::Result<Vec<Packaged>> {
        n.set(n.get() + 1);
        let folder = world.package(platform, n.get(), &[]);
        change(&folder);
        package::read(&folder, platform)
    };
    let (linux, windows) = (Platform::LinuxX64, Platform::WindowsX64);
    let write =
        |folder: &Path, name: &str, bytes: &[u8]| ssx_update::testkit::tree::write(&folder.join(name), bytes, true);
    assert_eq!(read(linux, &|_| ()).unwrap().len(), 11);
    refused(read(linux, &|f| std::fs::remove_file(f.join("avalanche-movie")).unwrap()), "avalanche-movie is missing");
    refused(read(linux, &|f| write(f, "avalanche-new", &program(linux, "x"))), "does not know");
    refused(read(linux, &|f| write(f, "lib.so", b"\x7fELF\x01\x01 32 bits")), "does not know");
    refused(read(linux, &|f| write(f, "avalanche-game", &program(windows, "x"))), "no program of linux-x64");
    refused(read(windows, &|f| write(f, "avalanche-game.exe", b"MZ")), "no program of windows-x64");
    refused(read(linux, &|f| write(f, "avalanche-game", b"#!/bin/sh\n")), "no program of linux-x64");
    refused(read(windows, &|f| write(f, "NUL.txt", b"x")), "Windows keeps");
    refused(read(linux, &|f| write(f, "a:b.txt", b"x")), "characters");
    #[cfg(unix)]
    {
        refused(read(linux, &|f| std::os::unix::fs::symlink("/etc/passwd", f.join("link")).unwrap()), "neither a file");
        refused(
            read(linux, &|f| ssx_update::testkit::tree::write(&f.join("ssx-assets"), &program(linux, "x"), false)),
            "executed",
        );
    }
    let moved = read(linux, &|folder| {
        std::fs::create_dir(folder.join("app")).unwrap();
        for name in names(folder).iter().filter(|name| *name != "app" && *name != "project-avalanche") {
            std::fs::rename(folder.join(name), folder.join("app").join(name)).unwrap();
        }
    });
    assert_eq!(moved.unwrap().iter().filter(|f| f.path.as_str().starts_with("app/")).count(), 11);
}

#[test]
fn a_storage_release_that_is_wrong_is_refused() {
    let world = World::new();
    world.build("0.5.0", 216, &[]);
    world.publish(Channel::Candidate, 216);
    world.build("0.5.0", 217, &[216]);
    let record = world.record();
    let lists: Vec<&Listed> = record.lists.values().collect();
    let objects = [world.storage(216)];
    let storage = world.storage(217);
    let check = |depth| check::storage(&storage, Olds { lists: &lists, folders: &objects }, depth, 1 << 30, 2);
    let good = check(Depth::Whole).unwrap();
    assert_eq!(good.patches, 14, "the seven programs of each system");
    let list = world.lists(217).remove(1).list;
    let game = list.files.iter().find(|f| f.path.as_str() == "app/avalanche-game").unwrap();
    let one = storage.join(game.whole.name());
    let bytes = std::fs::read(&one).unwrap();
    let mut other = bytes.clone();
    other[100] ^= 1;
    std::fs::write(&one, &other).unwrap();
    refused(check(Depth::Hashes), "other bytes than its name says");
    std::fs::write(&one, &bytes[1..]).unwrap();
    refused(check(Depth::Hashes), "bytes, and the list says");
    std::fs::remove_file(&one).unwrap();
    refused(check(Depth::Hashes), "missing");
    std::fs::write(&one, &bytes).unwrap();
    std::fs::write(storage.join("extra.txt"), b"x").unwrap();
    refused(check(Depth::Hashes), "no build list names it");
    std::fs::remove_file(storage.join("extra.txt")).unwrap();
    refused(
        check::storage(&storage, Olds { lists: &[], folders: &[] }, Depth::Hashes, 1 << 30, 2),
        "for a file of no published build",
    );
    refused(
        check::storage(&storage, Olds { lists: &lists, folders: &[] }, Depth::Whole, 1 << 30, 2),
        "in none of the folders",
    );
    check(Depth::Whole).unwrap();
    for (change, why) in [
        (&(|o: &mut json::Object| drop(o.remove("commit"))) as &dyn Fn(&mut json::Object), "no commit"),
        (&|o| drop(o.remove("protocol")), "no protocol"),
        (&|o| of(o, "data", |data| drop(data.remove("update"))), "data: no update"),
        (&|o| of(o, "data", |data| drop(data.remove("mods"))), "data: no mods"),
        (
            &|o| of(o, "data", |d| of(d, "mods", |mods| drop(mods.insert("writes".into(), Value::Number(9))))),
            "could not read the mods it writes",
        ),
        (&|o| file(o, "avalanche-game", |file| drop(file.remove("check"))), "with check"),
        (&|o| file(o, "ssx-assets", |file| drop(file.insert("check".into(), Value::Flag(true)))), "without check"),
        (
            &|o| {
                file(o, "avalanche-game", |file| {
                    of(file, "whole", |whole| drop(whole.insert("size".into(), Value::Number(5))))
                })
            },
            "the list says 5",
        ),
    ] {
        let before: Vec<Vec<u8>> = world.lists(217).into_iter().map(|listed| listed.bytes).collect();
        world.change_list(217, change);
        refused(check(Depth::Hashes), why);
        for name in names(&storage).iter().filter(|name| name.ends_with(".json")) {
            std::fs::remove_file(storage.join(name)).unwrap();
        }
        for bytes in before {
            std::fs::write(storage.join(format!("{}.json", Hash::of(&bytes))), bytes).unwrap();
        }
    }
    check(Depth::Whole).unwrap();
}

fn of(object: &mut json::Object, name: &str, change: impl FnOnce(&mut json::Object)) {
    let Some(Value::Object(inner)) = object.get_mut(name) else { panic!("no {name}") };
    change(inner);
}

fn file(object: &mut json::Object, name: &str, change: impl FnOnce(&mut json::Object)) {
    let Some(Value::List(files)) = object.get_mut("files") else { panic!("no files") };
    let is = |file: &&mut Value| {
        let Value::Object(file) = file else { return false };
        matches!(&file["path"], Value::Text(path) if path.trim_end_matches(".exe") == format!("app/{name}"))
    };
    let Some(Value::Object(file)) = files.iter_mut().find(is) else { panic!("no {name}") };
    change(file);
}

#[test]
fn a_patch_that_saves_little_is_not_published() {
    let world = World::new();
    world.build("0.5.0", 216, &[]);
    world.publish(Channel::Candidate, 216);
    world.build("0.5.0", 217, &[216]);
    let lists = world.lists(217);
    for file in lists.iter().flat_map(|l| &l.list.files).filter(|file| file.program) {
        let launcher = !file.path.as_str().starts_with("app/");
        assert_eq!(file.patches.len(), usize::from(!launcher), "{}", file.path);
    }
    let storage = world.storage(217);
    let before = std::cell::RefCell::new(BTreeSet::new());
    world.change_list(217, |object| {
        file(object, "avalanche-game", |file| {
            let Some(Value::Object(whole)) = file.get("whole") else { panic!("no whole file") };
            let Value::Number(most) = whole["size"] else { panic!("no size") };
            let Some(Value::List(patches)) = file.get_mut("patches") else { panic!("no patches") };
            let Value::Object(patch) = &mut patches[0] else { panic!("no patch") };
            let Value::Text(name) = &patch["sha256"] else { panic!("no name") };
            let path = storage.join(format!("{name}.bsdiff"));
            let mut bytes = std::fs::read(&path).unwrap();
            before.borrow_mut().insert(path);
            bytes.resize(usize::try_from(most * 9 / 10).unwrap(), 0);
            patch.insert("sha256".into(), Hash::of(&bytes).to_string().into());
            patch.insert("size".into(), Value::Number(bytes.len() as u64));
            std::fs::write(storage.join(format!("{}.bsdiff", Hash::of(&bytes))), bytes).unwrap();
        });
    });
    before.take().iter().for_each(|path| std::fs::remove_file(path).unwrap());
    let record = world.record();
    let lists: Vec<&Listed> = record.lists.values().collect();
    let read = check::storage(&storage, Olds { lists: &lists, folders: &[] }, Depth::Hashes, 1 << 30, 2);
    refused(read.map(drop), "saves less than 20 %");
}

#[test]
fn a_build_number_belongs_to_one_list() {
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Candidate, 217);
    let record = world.record();
    let of = |listed: &Listed| duties::of_a_build(&record, listed);
    let good = world.lists(217);
    assert!(good.iter().all(|listed| of(listed).is_empty()), "the same list is the same build");
    let changed = |change: &dyn Fn(&mut json::Object)| {
        let mut object = json::read(&good[1].bytes).unwrap();
        change(&mut object);
        Listed::read(json::write(&object)).unwrap()
    };
    let said = of(&changed(&|o| drop(o.insert("more".into(), Value::Number(1))))).join("\n");
    assert!(said.contains("published with another list: take a new number"), "{said}");
    let said = of(&changed(&|o| drop(o.insert("build".into(), Value::Number(218))))).join("\n");
    assert!(said.is_empty(), "a new number is another list: {said}");
    let other = changed(&|o| drop(o.insert("version".into(), "0.5.1".into())));
    assert!(of(&other).join("\n").contains("from another commit or version"));
}

#[test]
fn a_program_that_was_not_seen_to_start_is_refused() {
    let world = World::new();
    let read = |platform| (platform, package::read(&world.package(platform, 217, &[]), platform).unwrap());
    let packages = Platform::ALL.map(read);
    let checked = packages.iter().flat_map(|(_, files)| files).filter(|file| file.kind.check);
    let lines: Vec<String> = checked.map(|file| format!("{}  {}", file.hash, file.path)).collect();
    assert_eq!(lines.len(), 8, "the launcher, the game, the film decoder and the server of each system");
    package::self_checked(&packages, &[lines[..4].join("\n"), lines[4..].join("\n")]).unwrap();
    for at in 0..lines.len() {
        let mut without = lines.clone();
        without.remove(at);
        refused(package::self_checked(&packages, &without), "its self-check was not seen to end well");
    }
    refused(package::self_checked(&packages, &["all good".into()]), "no line of sha256sum");
}

#[test]
fn the_jobs_keep_to_their_memory() {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

    use crate::make::{Job, run};
    let (now, most, done) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let job = |memory: u64| {
        let (now, most, done) = (&now, &most, &done);
        Job::new(memory, move || {
            most.fetch_max(now.fetch_add(memory, SeqCst) + memory, SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(2));
            now.fetch_sub(memory, SeqCst);
            done.fetch_add(1, SeqCst);
            Ok(())
        })
    };
    run((1..=40).map(|n| job(n % 7 + 1)).collect(), 10, 8).unwrap();
    assert_eq!(done.load(SeqCst), 40);
    assert!((8..=10).contains(&most.load(SeqCst)), "{most:?}");
    refused(run(vec![job(1), job(11 << 20)], 10 << 20, 8), "a job needs 11 MB of memory, and 10 MB are allowed");
    assert_eq!(done.load(SeqCst), 40, "nothing begins that cannot end");
    refused(run(vec![Job::new(1, || Err(anyhow::anyhow!("no space")))], 10, 2), "no space");
    refused(run(vec![Job::new(1, || panic!("a job of the test"))], 10, 2), "a job panicked");
}

#[test]
fn the_finished_folder_is_the_build() {
    use ssx_update::disk::Folder;
    use ssx_update::record::{Install, Stored};

    use crate::finished;
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    let lists = world.lists(217);
    let storage = world.storage(217);
    std::fs::write(storage.join(format!("{}.zst", Hash([7; 32]))), vec![0; ssx_update::list::MAX_LIST + 1]).unwrap();
    for listed in lists {
        let platform = listed.list.platform;
        assert_eq!(crate::record::list_of(&storage, platform).unwrap().hash, listed.hash);
        let from = world.path(&format!("package-217-{}", platform.name()));
        let package = package::read(&from, platform).unwrap();
        let out = world.path(&format!("finished-{}", platform.name()));
        finished::folder(&listed, &package, &from, &out).unwrap();
        let folder = Folder::new(&out, platform);
        for file in &listed.list.files {
            assert_eq!(ssx_update::disk::hash(&folder.at(&file.path)).unwrap(), Some(file.hash), "{}", file.path);
            assert!(!file.program || ssx_update::disk::may_run(&folder.at(&file.path)));
        }
        assert!(out.join("recomplauncher.json").is_file());
        assert_eq!(std::fs::read(folder.installed()).unwrap(), listed.bytes);
        let Stored::Here(install) = Install::load(&folder.install()).unwrap() else { panic!("no install.json") };
        assert_eq!(install.platform(), Some(platform));
        assert_eq!([CORE, SERVER, TOOLS].map(|part| install.part(part)), [None, Some(true), Some(true)]);
        let other = |change: &dyn Fn(&mut Vec<Packaged>)| {
            let mut package = package.clone();
            change(&mut package);
            finished::folder(&listed, &package, &from, &world.path("never"))
        };
        refused(other(&|p| p[1].hash = Hash([1; 32])), "other bytes than build 217's");
        refused(other(&|p| drop(p.pop())), "build 217 has it");
        let more = "app/more.txt";
        let more = |p: &mut Vec<Packaged>| {
            let path = ssx_update::path::FilePath::parse(more, platform).unwrap();
            p.push(Packaged { path, ..p[1].clone() });
        };
        refused(other(&more), "build 217 has no such file");
        refused(finished::folder(&listed, &package, &from, &out), "not a new folder");
    }
}
