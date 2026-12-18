use std::cell::{Cell, RefCell};

use super::*;
use crate::disk::{Files, may_run};
use crate::testkit::disk::{Failing, Scratch, Unsynced};
use crate::testkit::docs::PointerOf;
use crate::testkit::publisher::{Publisher, ROOTS, STORE};
use crate::testkit::tree::{Build, Store, picture, quick, write};
use crate::testkit::{Key, NOW, hostile};
use crate::types::Platform;

const LAUNCHER: &str = "project-avalanche";

fn build(version: &str, number: u16) -> Build {
    let script = |what: &str| format!("#!/bin/sh\n# {what} {number}\n[ \"$1\" = --self-check ]\n").into_bytes();
    let (launcher, game, server) = (script("launcher"), script("game"), script("server"));
    let files = [
        (LAUNCHER, &launcher[..], "core"),
        ("app/avalanche-game", &game, "core"),
        ("app/avalanche-server", &server, "server"),
        ("app/fonts/OFL.txt", b"the same in every build", "core"),
        ("app/README.txt", version.as_bytes(), "core"),
    ];
    Build::new(version, number, &files)
}

#[derive(Default)]
struct Waits {
    received: Cell<u64>,
    written: Cell<u64>,
    download: Cell<Option<u64>>,
    stop: Cell<bool>,
}

impl Watch for Waits {
    fn stopped(&self) -> bool {
        self.stop.get()
    }

    fn received(&self, bytes: u64) {
        self.received.set(self.received.get() + bytes);
    }

    fn lost(&self, bytes: u64) {
        self.received.set(self.received.get() - bytes);
    }
}

impl Progress for Waits {
    fn written(&self, bytes: u64) {
        self.written.set(self.written.get() + bytes);
    }

    fn download(&self, bytes: u64) {
        self.download.set(Some(bytes));
    }
}

#[derive(Default)]
struct Saves {
    data: BTreeMap<Data, u64>,
    backed_up: RefCell<Vec<u16>>,
    full: bool,
}

impl Host for Saves {
    fn data(&self, _: &BuildList) -> BTreeMap<Data, u64> {
        self.data.clone()
    }

    fn back_up(&self, list: &BuildList) -> Result<(), String> {
        self.backed_up.borrow_mut().push(list.id.build);
        if self.full { Err("no space".into()) } else { Ok(()) }
    }
}

struct Set {
    _scratch: Scratch,
    folder: Folder,
    publisher: Publisher,
    trust: Trust,
    me: Me,
    pc: Time,
    saves: Saves,
}

impl Set {
    fn new(build: &Build, channel: Option<Channel>) -> Self {
        let scratch = Scratch::new("updater");
        let folder = Folder::new(scratch.path(), Platform::LinuxX64);
        match channel {
            Some(channel) => build.install(&folder, channel),
            None => {
                build.unpack(folder.root());
                write(&folder.installed(), &build.bytes, false);
            }
        }
        let publisher = Publisher::new();
        let trust = publisher.trust();
        let me = Me { version: build.list.id.version, build: Some(build.list.id.build), built: Time(0) };
        Self { _scratch: scratch, folder, publisher, trust, me, pc: NOW, saves: Saves::default() }
    }

    fn updater(&self) -> Updater<'_> {
        self.with(&Unsynced)
    }

    fn with<'a>(&'a self, files: &'a dyn Files) -> Updater<'a> {
        let (folder, trust) = (&self.folder, &self.trust);
        let times = Times::default();
        Updater { folder, disk: quick(files), net: &self.publisher.site, times, trust, me: self.me, pc: self.pc }
    }

    fn lock(&self) -> Lock {
        Lock::take(&self.folder).unwrap()
    }

    fn go(&self, channel: Option<Channel>) -> Result<Offer, Error> {
        let updater = self.updater();
        let checked = updater.check(channel)?;
        let news = checked.judged.and_then(|judged| judged.news).ok_or(Error::Refused("no news".into()))?;
        let here = updater.here()?;
        self.bring(&here, &updater.pointed(&here, &news)?)?;
        Ok(checked.offer.unwrap())
    }

    fn bring(&self, here: &Here, target: &Target) -> Result<Plan, Error> {
        let updater = self.updater();
        let lock = self.lock();
        let plan = updater.plan(here, target)?;
        let waits = Waits::default();
        let change = updater.prepare(&lock, here, target, &plan, &waits)?;
        let all = waits.download.get().unwrap_or(plan.download());
        assert_eq!(waits.received.get(), all, "every byte counted once");
        assert_eq!(waits.written.get(), plan.all().map(|c| c.file.size).sum::<u64>());
        updater.back_up(&change, &self.saves)?;
        updater.perform(&lock, &change)?;
        Ok(plan)
    }

    fn here(&self) -> Here {
        self.updater().here().unwrap()
    }

    fn is(&self, build: &Build, channel: Channel) {
        let here = self.here();
        assert_eq!((here.installed.list, here.channel), (Some(build.hash()), Some(channel)));
        let (updater, target) = (self.updater(), self.updater().itself(&here).unwrap());
        assert!(updater.plan(&here, &target).unwrap().nothing());
    }
}

#[test]
fn an_update_then_the_way_back() {
    let (old, new) = (build("0.5.0", 217), build("0.5.1", 221));
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &old, &[]);
    assert_eq!(set.updater().check(None).unwrap().offer, Some(Offer::Nothing));
    set.publisher.publish(Channel::Release, &new, &[]);
    set.publisher.site.asked();
    assert_eq!(set.go(None).unwrap(), Offer::Update);
    set.is(&new, Channel::Release);
    let objects = set.publisher.site.asked().into_iter().filter(|p| p.contains(".zst")).count();
    assert_eq!(objects, 3, "the font is the same, the server no part the player has");
    set.publisher.publish(Channel::Release, &old, &[221]);
    set.publisher.site.asked();
    assert_eq!(set.go(None).unwrap(), Offer::GoBack);
    set.is(&old, Channel::Release);
    let asked = set.publisher.site.asked();
    assert!(asked.iter().all(|path| path.contains("/v1/")), "{asked:?}");
    assert_eq!(*set.saves.backed_up.borrow(), [221, 217], "before each change");
    let here = set.here();
    assert_eq!(here.kept.as_ref().unwrap().1.id.build, 221);
    assert!(Updater::withdrawn(&here, &new.list.id) && !Updater::withdrawn(&here, &old.list.id));
}

#[test]
fn going_back_needs_no_network() {
    let (old, new) = (build("0.5.0", 217), build("0.5.1", 221));
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    set.go(None).unwrap();
    for host in [ROOTS[0], ROOTS[1], STORE] {
        set.publisher.site.block(host, true);
    }
    let here = set.here();
    let plan = set.bring(&here, &set.updater().back(&here).unwrap()).unwrap();
    assert_eq!(plan.download(), 0);
    set.is(&old, Channel::Release);
    let here = set.here();
    write(&here.kept.as_ref().unwrap().0.join("app/avalanche-game"), b"spoiled", true);
    let before = picture(&set.folder);
    let why = set.bring(&here, &set.updater().back(&here).unwrap()).unwrap_err();
    assert!(matches!(why, Error::Download { .. }), "{why}");
    assert_eq!(picture(&set.folder), before);
}

#[test]
fn release_dev_release() {
    let (release, dev) = (build("0.5.0", 217), build("0.6.0-dev", 230));
    let set = Set::new(&release, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &release, &[]);
    set.publisher.publish(Channel::Dev, &dev, &[]);
    assert_eq!(set.go(Some(Channel::Dev)).unwrap(), Offer::Update);
    set.is(&dev, Channel::Dev);
    assert_eq!(set.updater().check(None).unwrap().channel, Some(Channel::Dev));
    assert_eq!(set.go(Some(Channel::Release)).unwrap(), Offer::Newer);
    set.is(&release, Channel::Release);
    set.publisher.publish(Channel::Candidate, &release, &[]);
    assert_eq!(set.updater().check(Some(Channel::Candidate)).unwrap().offer, Some(Offer::Nothing));
    set.updater().set_channel(&set.lock(), Channel::Candidate).unwrap();
    set.is(&release, Channel::Candidate);
}

#[test]
fn a_repair_works_without_a_key_list_that_counts() {
    let build = build("0.5.0", 217);
    let mut set = Set::new(&build, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &build, &[]);
    set.updater().check(None).unwrap();
    (set.pc, set.me.built) = (NOW.plus_days(800), NOW);
    set.publisher.site.block(ROOTS[0], true);
    set.publisher.site.block(ROOTS[1], true);
    assert!(set.updater().check(None).unwrap().no_keys);
    write(&set.folder.root().join("app/avalanche-game"), b"damaged", true);
    std::fs::remove_file(set.folder.root().join("app/README.txt")).unwrap();
    let here = set.here();
    let plan = set.bring(&here, &set.updater().itself(&here).unwrap()).unwrap();
    assert_eq!((plan.comes.len(), plan.keep), (2, Keep::Repair));
    set.is(&build, Channel::Release);
    assert!(set.saves.backed_up.borrow().is_empty(), "the same build");
}

#[test]
fn parts_come_and_go() {
    let build = build("0.5.0", 217);
    let set = Set::new(&build, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &build, &[]);
    set.updater().check(None).unwrap();
    let server = set.folder.root().join("app/avalanche-server");
    for wanted in [false, true] {
        let mut here = set.here();
        set.updater().set_parts(&set.lock(), &mut here, &[("server".to_owned(), wanted)].into()).unwrap();
        set.bring(&here, &set.updater().itself(&here).unwrap()).unwrap();
        assert_eq!(server.exists(), wanted);
        set.is(&build, Channel::Release);
    }
    assert!(may_run(&server));
    let set = Set::new(&build, Some(Channel::Release));
    let new = self::build("0.5.1", 221);
    set.publisher.publish(Channel::Release, &new, &[]);
    set.go(None).unwrap();
    assert!(!set.folder.root().join("app/avalanche-server").exists());
}

#[test]
fn a_folder_of_04_is_converted() {
    let new = build("0.5.0", 217);
    let mut set = Set::new(&new, None);
    std::fs::remove_dir_all(set.folder.root().join("app")).unwrap();
    std::fs::remove_dir_all(set.folder.update()).unwrap();
    for name in ["avalanche-game", "avalanche-server", "README.txt", "fonts/OFL.txt"] {
        write(&set.folder.root().join(name), b"0.4.4's", !name.contains('.'));
    }
    set.publisher.publish(Channel::Candidate, &new, &[]);
    set.publisher.publish(Channel::Release, &build("0.4.9", 200), &[]);
    let checked = set.updater().check(None).unwrap();
    assert_eq!(checked.found, Some(ChannelFound::Channel(Channel::Candidate)));
    assert_eq!(checked.offer, Some(Offer::Complete));
    set.go(None).unwrap();
    set.is(&new, Channel::Candidate);
    let left: Vec<_> = picture(&set.folder).into_keys().filter(|path| !path.starts_with("app/")).collect();
    assert_eq!(left, ["channel", "install.json", LAUNCHER, "update/installed.json"]);
    assert_eq!(set.here().install.part("server"), Some(true), "0.4.x brought it");
    assert_eq!(set.here().kept, None, "no way back to a build without a list");
    std::fs::remove_file(set.folder.installed()).unwrap();
    set.me.build = None;
    assert!(matches!(set.updater().here(), Err(Error::Local)));
}

#[test]
fn a_new_folder_finds_or_asks_its_channel() {
    let release = build("0.5.0", 217);
    let set = Set::new(&release, None);
    assert_eq!(set.here().channel, None);
    for root in ROOTS {
        set.publisher.site.block(root, true);
    }
    assert_eq!(set.updater().check(None).unwrap().found, Some(ChannelFound::Later));
    for root in ROOTS {
        set.publisher.site.block(root, false);
    }
    assert_eq!(set.updater().check(None).unwrap().found, Some(ChannelFound::Ask));
    set.publisher.publish(Channel::Release, &release, &[]);
    assert_eq!(set.updater().check(None).unwrap().found, Some(ChannelFound::Channel(Channel::Release)));
    assert_eq!(set.here().channel, Some(Channel::Release), "written down");
    write(&set.folder.installed(), &build("0.5.1", 221).bytes, false);
    assert_eq!(set.here().channel, None);
}

#[test]
fn a_new_folder_of_a_dev_build_asks_the_dev_channel() {
    let dev = build("0.6.0-dev", 230);
    let set = Set::new(&dev, None);
    set.publisher.publish(Channel::Dev, &dev, &[]);
    let checked = set.updater().check(None).unwrap();
    assert_eq!(checked.found, Some(ChannelFound::Channel(Channel::Dev)));
    assert_eq!(checked.offer, Some(Offer::Nothing));
    let newer = build("0.6.0-dev", 231);
    set.publisher.publish(Channel::Dev, &newer, &[]);
    std::fs::remove_file(set.folder.state()).unwrap();
    assert_eq!(set.updater().check(None).unwrap().offer, Some(Offer::Update));
    set.go(None).unwrap();
    set.is(&newer, Channel::Dev);
}

#[test]
fn a_program_that_does_not_start_stops_the_update() {
    let old = build("0.5.0", 217);
    let files = [
        (LAUNCHER, &b"#!/bin/sh\n[ \"$1\" = --self-check ]\n"[..], "core"),
        ("app/avalanche-game", b"#!/nothing/here\n", "core"),
    ];
    for (bad, says) in [(&b"#!/bin/sh\nexit 3\n"[..], "exit status: 3"), (b"#!/nothing/here\n", "No such file")] {
        let new = Build::new("0.5.1", 221, &[files[0], ("app/avalanche-game", bad, "core")]);
        let set = Set::new(&old, Some(Channel::Release));
        set.publisher.publish(Channel::Release, &new, &[]);
        let before = picture(&set.folder);
        let why = set.go(None).unwrap_err();
        assert!(matches!(&why, Error::SelfCheck { program, .. } if program == "app/avalanche-game"), "{why}");
        assert!(why.to_string().contains(says), "{why}");
        let mut after = picture(&set.folder);
        after.remove("install.json");
        assert_eq!(after, before);
    }
    let scratch = Scratch::new("hangs");
    let hangs = scratch.path().join("hangs");
    write(&hangs, b"#!/bin/sh\nexec sleep 100\n", true);
    let began = Instant::now();
    let why = crate::stage::self_check(&hangs, std::time::Duration::from_millis(300), &|| false).unwrap_err();
    assert!(why.to_string().contains("did not end") && began.elapsed().as_secs() < 20);
}

#[test]
fn what_cannot_be_done_changes_nothing() {
    let (old, new) = (build("0.5.0", 217), build("0.5.1", 221));
    let mut set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    let before = picture(&set.folder);
    let same = |set: &Set| {
        let mut now = picture(&set.folder);
        now.remove("install.json");
        assert_eq!(now, before);
        assert_eq!(look(&set.folder.journal()).unwrap(), Found::Nothing);
    };
    set.saves.full = true;
    assert!(set.go(None).unwrap_err().to_string().contains("backed up"));
    same(&set);
    set.publisher.point(&set.publisher.pointer_to(Channel::Release, &new));
    let held = set.lock();
    let checked = set.updater().check(None).unwrap();
    assert_eq!(checked.offer, Some(Offer::Update));
    assert!(matches!(checked.unwritten, Some(Error::Busy)));
    drop(held);
    assert!(set.updater().check(None).unwrap().unwritten.is_none());
    let held = set.lock();
    assert!(set.updater().check(None).unwrap().unwritten.is_none(), "nothing new was learnt");
    drop(held);
    write(&set.folder.install(), b"{\"format\": 2}", false);
    assert!(matches!(set.updater().here(), Err(Error::Newer(_))));
    write(&set.folder.install(), b"{\"format\": 1, \"platform\": \"windows-x64\"}", false);
    assert!(matches!(set.updater().here(), Err(Error::OtherSystem(Platform::WindowsX64))));
    std::fs::remove_file(set.folder.install()).unwrap();
    let (updater, waits) = (set.updater(), Waits::default());
    waits.stop.set(true);
    let news = updater.check(None).unwrap().judged.unwrap().news.unwrap();
    let here = updater.here().unwrap();
    let target = updater.pointed(&here, &news).unwrap();
    let plan = updater.plan(&here, &target).unwrap();
    let lock = set.lock();
    assert!(matches!(updater.prepare(&lock, &here, &target, &plan, &waits), Err(Error::Stopped)));
    same(&set);
    waits.stop.set(false);
    let change = updater.prepare(&lock, &here, &target, &plan, &waits).unwrap();
    set.publisher.site.asked();
    assert_eq!(updater.work().staged_change(), Some(change.clone()));
    assert_eq!(updater.staged_list(&change).unwrap().id, new.list.id);
    updater.perform(&lock, &change).unwrap();
    assert!(set.publisher.site.asked().is_empty());
    set.is(&new, Channel::Release);
    drop(lock);
    let failing = Failing::cut_at(0, crate::testkit::disk::When::Before);
    set.publisher.publish(Channel::Release, &build("0.5.2", 230), &[]);
    let checked = set.with(&failing).check(None).unwrap();
    assert!(matches!(checked.unwritten, Some(Error::Disk(_))));
}

#[test]
fn every_hostile_case_ends_as_it_should() {
    let mut wrong = Vec::new();
    for case in hostile::cases() {
        let scene = hostile::Scene::new(Publisher::new());
        let site = scene.publisher.site.clone();
        let began = Instant::now();
        let (then, why) = case.run(&scene, &site, Times::default());
        println!("{:60} {:5} ms {then:?}: {why}", case.name, began.elapsed().as_millis());
        if then != case.then {
            wrong.push(format!("{}: {then:?} instead of {:?} ({why})", case.name, case.then));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn large(version: &str, number: u16) -> Build {
    let script = |what: &str| format!("#!/bin/sh\n# {what} {number}\n[ \"$1\" = --self-check ]\n").into_bytes();
    let mut data: Vec<u8> = (0..20_000u32).flat_map(|i| crate::types::Hash::of(&i.to_le_bytes()).0).collect();
    data.iter_mut().step_by(9973).for_each(|byte| *byte ^= number as u8);
    let (launcher, data) = (script("launcher"), data);
    let files = [(LAUNCHER, &launcher[..], "core"), ("app/data.bin", &data, "core"), ("app/twice.bin", &data, "core")];
    Build::new(version, number, &files)
}

#[test]
fn a_patch_instead_of_the_whole_file() {
    let old = large("0.5.0", 217);
    let (plain, new) = (large("0.5.1", 221), large("0.5.1", 221).patched_from(&old));
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    let updater = set.updater();
    let news = updater.check(None).unwrap().judged.unwrap().news.unwrap();
    let here = set.here();
    let target = updater.pointed(&here, &news).unwrap();
    let plan = updater.plan(&here, &target).unwrap();
    let (patch, whole) = (new.list.files[1].patches[0].object.size, new.list.files[1].whole.size);
    let launcher = new.list.files[0].whole.size;
    assert_eq!(plan.download(), patch + launcher);
    assert!(patch < 2000 && whole > 600_000, "{patch} {whole}");
    let without = plain.plan_from(&set.folder, Some(&old), &|_| true).unwrap();
    assert_eq!(plan.space(&set.folder), without.space(&set.folder) + patch + 4096);
    set.publisher.site.asked();
    set.bring(&here, &target).unwrap();
    set.is(&new, Channel::Release);
    let asked = set.publisher.site.asked();
    let ended = |ending: &str| asked.iter().filter(|path| path.contains(ending)).count();
    assert_eq!((ended(".bsdiff"), ended(".zst")), (1, 1), "{asked:?}");
    let next = large("0.5.2", 230).patched_from(&old);
    set.publisher.publish(Channel::Release, &next, &[]);
    set.go(None).unwrap();
    let asked = set.publisher.site.asked();
    assert!(asked.iter().any(|path| path.contains(".bsdiff")), "{asked:?}");
    set.is(&next, Channel::Release);
}

#[test]
fn a_patch_that_fails_is_not_tried_again() {
    let old = large("0.5.0", 217);
    let new = large("0.5.1", 221).with_patches(&old, |_, old, new| {
        let mut raw = crate::testkit::patches::raw(old, new);
        raw.differences[5] ^= 1;
        raw.patch()
    });
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    let whole = format!("{STORE}/build-221/{}", new.list.files[1].whole.name());
    let file = new.objects[&new.list.files[1].whole.name()].clone();
    set.publisher.site.put(&whole, crate::testkit::site::Serve::Status(503));
    assert!(matches!(set.go(None), Err(Error::Download { .. })));
    let patch = &new.list.files[1].patches[0].object;
    let note = std::fs::read_to_string(set.folder.failed(patch)).unwrap();
    assert!(note.starts_with("app/data.bin: other bytes"), "{note}");
    assert!(!set.folder.objects().join(patch.name()).exists());
    set.publisher.site.put(&whole, crate::testkit::site::Serve::File(file));
    set.publisher.site.asked();
    set.go(None).unwrap();
    set.is(&new, Channel::Release);
    let asked = set.publisher.site.asked();
    assert!(!asked.iter().any(|path| path.contains(".bsdiff")), "{asked:?}");
    assert!(!set.folder.objects().exists(), "the note goes with the objects");
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    set.go(None).unwrap();
    set.is(&new, Channel::Release);
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    for object in new.list.files[1].patches.iter().map(|p| &p.object).chain([&new.list.files[1].whole]) {
        set.publisher
            .site
            .put(format!("{STORE}/build-221/{}", object.name()), crate::testkit::site::Serve::Status(503));
    }
    assert!(matches!(set.go(None), Err(Error::Download { .. })));
    assert_eq!(look(&set.folder.failed(patch)).unwrap(), Found::Nothing);
    let set = Set::new(&old, Some(Channel::Release));
    let good = large("0.5.1", 221).patched_from(&old);
    set.publisher.publish(Channel::Release, &good, &[]);
    for name in ["app/data.bin", "app/twice.bin"] {
        write(&set.folder.root().join(name), b"damaged", false);
    }
    set.go(None).unwrap();
    set.is(&good, Channel::Release);
    assert!(!set.publisher.site.asked().iter().any(|path| path.contains(".bsdiff")));
}

#[test]
fn a_file_that_changed_after_the_plan_is_no_fault_of_the_patch() {
    let old = large("0.5.0", 217);
    let new = large("0.5.1", 221).patched_from(&old);
    let set = Set::new(&old, Some(Channel::Release));
    let plan = new.plan_from(&set.folder, Some(&old), &|_| true).unwrap();
    assert!(plan.comes.iter().any(|comes| comes.patch.is_some()));
    write(&set.folder.root().join("app/data.bin"), b"another file", false);
    std::fs::create_dir_all(set.folder.objects()).unwrap();
    let store = Store::new(&set.folder, vec![&new]);
    let updater = set.updater();
    let to = crate::stage::New { list: &new.list, bytes: &new.bytes, channel: Some(Channel::Release) };
    let of = Some(old.hash().to_string());
    let before = Before { list: Some(old.hash()), channel: Some(Channel::Release), of };
    updater.work().stage(&plan, to, before, &store).unwrap();
    let patch = &new.list.files[1].patches[0].object;
    assert_eq!(look(&set.folder.failed(patch)).unwrap(), Found::Nothing, "the next try may begin with it");
    assert!(store.asked.borrow().contains(&new.list.files[1].whole.name()));
}

#[test]
fn a_pause_in_a_patch_goes_on_later() {
    let old = large("0.5.0", 217);
    let new = large("0.5.1", 221).patched_from(&old);
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    let patch = new.list.files[1].patches[0].object.clone();
    let whole = set.folder.objects().join(patch.name());
    write(&whole, &new.objects[&patch.name()], false);
    let mut out = Vec::new();
    let data = std::fs::read(set.folder.root().join("app/data.bin")).unwrap();
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 2
    };
    let patching = crate::patch::Patching {
        old: std::io::Cursor::new(&data),
        old_size: data.len() as u64,
        patch: &|| std::fs::File::open(&whole),
        patch_size: patch.size,
        size: new.list.files[1].size,
        hash: &new.list.files[1].hash,
        limit: crate::patch::LIMIT,
        stop: &stop,
    };
    let why = crate::patch::apply(patching, &mut out).unwrap_err();
    assert_eq!(why.kind(), io::ErrorKind::Interrupted);
    assert!(!out.is_empty() && out.len() < data.len());
    set.go(None).unwrap();
    set.is(&new, Channel::Release);
    assert!(!set.publisher.site.asked().iter().any(|path| path.contains(".bsdiff")), "it was there");
}

#[test]
fn a_new_epoch_ends_a_thiefs_counter() {
    let (old, new) = (build("0.5.0", 217), build("0.5.1", 221));
    let mut set = Set::new(&old, Some(Channel::Release));
    let stolen = PointerOf { counter: crate::json::LARGEST, ..set.publisher.pointer_to(Channel::Release, &old) };
    set.publisher.point(&stolen);
    set.updater().check(None).unwrap();
    set.publisher.publish(Channel::Release, &new, &[]);
    assert_eq!(set.updater().check(None).unwrap().offer, Some(Offer::Nothing), "the thief's counter stands above");
    set.publisher.keys.insert(Channel::Release, Key::new());
    set.publisher.publish_keys(2, NOW);
    set.publisher.store(&new);
    set.publisher.point(&PointerOf { epoch: 2, ..set.publisher.pointer_to(Channel::Release, &new) });
    assert_eq!(set.go(None).unwrap(), Offer::Update);
    set.is(&new, Channel::Release);
}

#[test]
fn another_channels_old_news_are_no_way_there() {
    let (release, dev) = (build("0.5.0", 217), build("0.6.0-dev", 230));
    let set = Set::new(&release, Some(Channel::Release));
    set.publisher.publish_keys(1, NOW);
    set.publisher.store(&dev);
    let created = NOW.plus_days(-200);
    set.publisher.point(&PointerOf { created, ..set.publisher.pointer_to(Channel::Dev, &dev) });
    let before = picture(&set.folder);
    let why = set.go(Some(Channel::Dev)).unwrap_err();
    assert!(why.to_string().contains("too old"), "{why}");
    assert_eq!(picture(&set.folder), before);
}

#[test]
fn later_members_are_kept() {
    let build = build("0.5.0", 217);
    let set = Set::new(&build, Some(Channel::Release));
    let state = format!(
        r#"{{"format":1,"channel":"release","of":"{}","later":{{"a":[1,2]}},"pointers":{{"nightly":"x"}}}}"#,
        build.hash()
    );
    write(&set.folder.state(), state.as_bytes(), false);
    write(&set.folder.install(), br#"{"format":1,"platform":"linux-x64","how":"setup","later":true}"#, false);
    set.publisher.publish(Channel::Release, &self::build("0.5.1", 221), &[]);
    set.go(None).unwrap();
    let state = std::fs::read_to_string(set.folder.state()).unwrap();
    assert!(state.contains("\"later\"") && state.contains("\"nightly\""), "{state}");
    let install = std::fs::read_to_string(set.folder.install()).unwrap();
    assert!(install.contains("\"later\"") && install.contains("\"setup\""), "{install}");
}

#[test]
fn what_a_build_cannot_read_is_known_before() {
    let mut list = build("0.5.0", 217).list;
    let reads = Formats { reads_from: 2, reads_to: 4, writes: 4 };
    list.data = [(Data::Profiles, reads), (Data::Settings, reads)].into();
    let here = [(Data::Profiles, 5), (Data::Settings, 4), (Data::Mods, 9)].into();
    assert_eq!(unreadable(&list, &here), [(Data::Profiles, 5, reads)]);
    assert_eq!(unreadable(&list, &[(Data::Profiles, 1)].into()), [(Data::Profiles, 1, reads)]);
}

#[test]
fn a_missing_file_is_seen_without_reading_the_others() {
    let here = build("0.5.0", 217);
    let set = Set::new(&here, Some(Channel::Release));
    let lacks = || set.updater().lacks(&set.here()).unwrap().iter().map(|f| f.as_str().to_owned()).collect::<Vec<_>>();
    assert!(lacks().is_empty());
    std::fs::remove_file(set.folder.root().join("app/avalanche-server")).unwrap();
    assert!(lacks().is_empty(), "a part the player does not have");
    std::fs::remove_file(set.folder.root().join("app/fonts/OFL.txt")).unwrap();
    write(&set.folder.root().join("app/avalanche-game"), b"short", true);
    assert_eq!(lacks(), ["app/avalanche-game", "app/fonts/OFL.txt"]);
}

#[test]
fn a_prepared_change_is_thrown_away_or_too_late() {
    let (old, new) = (build("0.5.0", 217), build("0.5.1", 221));
    let set = Set::new(&old, Some(Channel::Release));
    set.publisher.publish(Channel::Release, &new, &[]);
    let updater = set.updater();
    let news = updater.check(None).unwrap().judged.unwrap().news.unwrap();
    let here = set.here();
    let target = updater.pointed(&here, &news).unwrap();
    let plan = updater.plan(&here, &target).unwrap();
    let before = picture(&set.folder);
    let lock = set.lock();
    updater.prepare(&lock, &here, &target, &plan, &Waits::default()).unwrap();
    assert!(updater.work().staged_change().is_some());
    updater.discard(&lock).unwrap();
    assert!(updater.work().staged_change().is_none() && !set.folder.stage().exists());
    let mut after = picture(&set.folder);
    assert!(after.remove("install.json").is_some(), "which parts the player has stays written down");
    assert_eq!(after, before);
    drop(lock);
    set.bring(&here, &target).unwrap();
    let why = updater.prepare(&set.lock(), &here, &target, &plan, &Waits::default()).unwrap_err();
    assert!(matches!(why, Error::Changed(_)), "{why}");
    set.is(&new, Channel::Release);
}
