use std::cell::RefCell;
use std::fs;

use ssx_update::fetch::{Times, Transport};
use ssx_update::pointer::Addresses;
use ssx_update::record::{Install, Stored};
use ssx_update::testkit::publisher::Publisher;
use ssx_update::testkit::site::Server;
use ssx_update::testkit::site::Site;
use ssx_update::testkit::tree::{Build, picture, write};
use ssx_update::types::Time;
use ssx_update::updater::{Me, Trust};

use super::*;
use crate::data_folder::tests::{Cut, Scratch};
use crate::menu_entry::Whose;

fn build() -> Build {
    let files = [
        ("project-avalanche", &b"launcher"[..], "core"),
        ("app/avalanche-game", b"game", "core"),
        ("app/fonts/a.ttf", b"font", "core"),
        ("app/avalanche-server", b"server", "server"),
        ("app/ssx-assets", b"tools", "tools"),
    ];
    Build::new("0.5.0", 217, &files)
}

struct Case {
    s: Scratch,
    from: Folder,
    menu: Places,
    trust: Trust,
    net: Box<dyn Transport>,
    me: Me,
}

impl Case {
    fn new(name: &str) -> Self {
        let s = Scratch::new(name);
        let from = Folder::new(s.at("Downloads/ProjectAvalanche"), Platform::LinuxX64);
        let menu = Places { data: s.at("data") };
        let me = Me { version: build().list.id.version, build: Some(217), built: Time(0) };
        s.put("player/settings.json", "{}");
        Self { s, from, menu, trust: Trust::default(), net: Box::new(Site::default()), me }
    }

    fn updater<'a>(&'a self, files: &'a dyn Files) -> Updater<'a> {
        let disk = Patient::new(files);
        let (net, trust, me) = (self.net.as_ref(), &self.trust, self.me);
        Updater { folder: &self.from, disk, net, times: Times::default(), trust, me, pc: crate::updater::pc() }
    }

    fn install(&self, folder: &str, files: &dyn Files, calls: &RefCell<Vec<(PathBuf, bool)>>) -> Result<Done, String> {
        let updater = self.updater(&Real);
        let target = this_build(&updater, BuildId { version: self.me.version, build: 217 })?;
        let parts = BTreeMap::from([("server".to_owned(), false), ("tools".to_owned(), true)]);
        let place = judge(&self.s.at(folder), &target, &parts, &self.s.at("player")).map_err(|r| format!("{r:?}"))?;
        let chosen = Chosen { place, parts, links: true };
        let links = |launcher: &Path, on: bool| {
            calls.borrow_mut().push((launcher.to_path_buf(), on));
            Ok(())
        };
        let shared = Shared::default();
        install(&self.updater(files), &target, &chosen, &self.menu, &links, files, &Waits(&shared, None))
    }
}

#[test]
fn a_new_folder_gets_the_build_by_its_list_and_the_unpacked_one_stays_as_it_is() {
    let case = Case::new("install-new");
    build().install(&case.from, ssx_update::types::Channel::Release);
    case.s.put("Downloads/ProjectAvalanche/my notes.txt", "mine");
    let before = picture(&case.from);
    let calls = RefCell::new(Vec::new());
    let done = case.install("Games", &Real, &calls).unwrap();
    let into = Folder::new(case.s.at("Games"), Platform::LinuxX64);
    assert_eq!(done, Done::Elsewhere(into.launcher()));
    let got = picture(&into);
    let files: Vec<_> = got.keys().filter(|path| !path.starts_with("update/")).map(String::as_str).collect();
    let names =
        ["app/avalanche-game", "app/fonts/a.ttf", "app/ssx-assets", "channel", "install.json", "project-avalanche"];
    assert_eq!(files, names);
    assert_eq!(got["channel"], format!("release of {}", build().hash()));
    assert_eq!(fs::read(into.installed()).unwrap(), build().bytes, "the list byte for byte");
    let Ok(Stored::Here(install)) = Install::load(&into.install()) else { panic!("install.json") };
    assert_eq!(
        (install.how(), install.part("server"), install.part("tools")),
        (Some("setup"), Some(false), Some(true))
    );
    assert_eq!(menu_entry::whose(&case.menu, &into.launcher()), Ok(Whose::Ours));
    assert_eq!(*calls.borrow(), [(into.launcher(), true)]);
    assert_eq!(picture(&case.from), before, "the unpacked folder is the new launcher's to remove");
}

#[test]
fn a_folder_of_0_4_is_installed_by_the_list_a_signed_pointer_names() {
    let mut case = Case::new("install-flat");
    for (path, bytes) in
        [("project-avalanche", &b"launcher"[..]), ("avalanche-game", b"game"), ("ssx-assets", b"tools")]
    {
        write(&case.from.root().join(path), bytes, !path.contains('.'));
    }
    let calls = RefCell::new(Vec::new());
    assert!(case.install("Games", &Real, &calls).is_err());
    assert!(!case.s.at("Games").exists() && calls.borrow().is_empty());
    let site = Site::default();
    let server = Server::start(site.clone()).unwrap();
    let mut publisher = Publisher::at(site, move |host| server.address(host));
    publisher.now = crate::updater::pc();
    publisher.publish_keys(1, publisher.now);
    publisher.publish(ssx_update::types::Channel::Candidate, &build(), &[]);
    case.trust = publisher.trust();
    case.net = Box::new(crate::updater::net::Web::new(Addresses::HttpsOrThisPc).unwrap());
    case.install("Games", &Real, &calls).unwrap();
    let into = Folder::new(case.s.at("Games"), Platform::LinuxX64);
    assert_eq!(fs::read(into.installed()).unwrap(), build().bytes, "the signed list");
    assert_eq!(fs::read(into.root().join("app/fonts/a.ttf")).unwrap(), b"font");
    assert_eq!(fs::read(into.root().join("app/ssx-assets")).unwrap(), b"tools");
    assert!(!into.root().join("app/avalanche-server").exists(), "a part the player did not tick");
}

#[test]
fn every_write_cut_once_is_cured_by_the_next_install() {
    let (clean, writes) = {
        let case = Case::new("install-clean");
        build().install(&case.from, ssx_update::types::Channel::Release);
        let counted = Cut::after(u32::MAX);
        case.install("Games", &counted, &RefCell::new(Vec::new())).unwrap();
        (picture(&Folder::new(case.s.at("Games"), Platform::LinuxX64)), u32::MAX - counted.left())
    };
    let mut cuts = 0;
    for steps in 0.. {
        let case = Case::new("install-cut");
        build().install(&case.from, ssx_update::types::Channel::Release);
        let calls = RefCell::new(Vec::new());
        if case.install("Games", &Cut::after(steps), &calls).is_ok() {
            break;
        }
        cuts += 1;
        let into = Folder::new(case.s.at("Games"), Platform::LinuxX64);
        let empty = || fs::read_dir(into.root()).is_ok_and(|mut entries| entries.next().is_none());
        assert!(!into.root().exists() || empty() || into.install().is_file(), "after {steps} steps");
        case.install("Games", &Real, &calls).unwrap();
        assert_eq!(picture(&into), clean, "cut after {steps} steps");
        assert_eq!(menu_entry::whose(&case.menu, &into.launcher()), Ok(Whose::Ours), "cut after {steps} steps");
    }
    assert_eq!(cuts, writes, "every write was cut once");
    assert!(cuts > 20, "{cuts} cuts");
}

#[test]
fn the_folder_itself_gets_the_entry_and_its_word_last() {
    let case = Case::new("install-here");
    build().install(&case.from, ssx_update::types::Channel::Release);
    let calls = RefCell::new(Vec::new());
    assert_eq!(case.install("Downloads/ProjectAvalanche", &Cut::after(0), &calls).map_err(|_| ()), Err(()));
    assert!(!crate::setup_offer::by_setup(case.from.root()), "nothing says Setup before the entry is there");
    assert_eq!(case.install("Downloads/ProjectAvalanche", &Real, &calls), Ok(Done::Here));
    assert!(crate::setup_offer::by_setup(case.from.root()));
    assert_eq!(menu_entry::whose(&case.menu, &case.from.launcher()), Ok(Whose::Ours));
    assert_eq!(*calls.borrow(), [(case.from.launcher(), true)]);
}

#[test]
fn a_folder_the_rules_refuse_or_that_is_not_ours_is_not_touched() {
    let case = Case::new("install-refused");
    build().install(&case.from, ssx_update::types::Channel::Release);
    case.s.put("Other Game/Project Avalanche/save.dat", "another program's");
    case.s.put("a file", "a file");
    let calls = RefCell::new(Vec::new());
    for folder in ["Other Game", "player", "Downloads/ProjectAvalanche/app", "a file", "a file/below"] {
        let before = case.s.picture();
        assert!(case.install(folder, &Real, &calls).is_err(), "{folder}");
        assert_eq!(case.s.picture(), before, "{folder}");
    }
    assert!(calls.borrow().is_empty());
}
