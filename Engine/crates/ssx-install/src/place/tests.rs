use std::sync::atomic::{AtomicU32, Ordering};

use ssx_core::layout::{GAME, LAUNCHER, file_name};
use ssx_update::disk::Real as Disk;
use ssx_update::record::{Install, PORTABLE, SETUP};

use super::*;
use crate::found::Layout;

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ssx-install {name} {} {number}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(resolve(&dir).unwrap())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn dir(&self, path: &str) -> PathBuf {
        let dir = path.split('/').fold(self.0.clone(), |at, name| at.join(name));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn file(&self, path: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let file = path.split('/').fold(self.0.clone(), |at, name| at.join(name));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, bytes).unwrap();
        file
    }

    pub(crate) fn picture(&self) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
                let name = entry.path().strip_prefix(root).unwrap().display().to_string().replace('\\', "/");
                out.push(name);
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), root, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.0, &self.0, &mut out);
        out.sort();
        out
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(to, at).is_err() {
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
        assert!(made.status.success(), "no link can be made here: {made:?}");
    }
}

struct Computer {
    volume: Volume,
    other: Option<(PathBuf, Volume)>,
    far: Vec<PathBuf>,
    system: Vec<PathBuf>,
    personal: Vec<(Personal, PathBuf)>,
    cloud: Vec<PathBuf>,
    files: Box<dyn Files>,
}

const DISK: Volume =
    Volume { drive: Drive::Fixed, kind: FileSystem::Other, free: 100 << 30, starts_programs: true, keeps_rights: true };

impl Default for Computer {
    fn default() -> Self {
        let (far, system, personal, cloud) = Default::default();
        Self { volume: DISK, other: None, far, system, personal, cloud, files: Box::new(Disk) }
    }
}

impl Machine for Computer {
    fn drive(&self, path: &Path) -> Drive {
        if self.far.iter().any(|dir| is_below(path, dir)) { Drive::Network } else { Drive::Fixed }
    }

    fn volume(&self, dir: &Path) -> io::Result<Volume> {
        assert!(dir.is_dir(), "asked about a folder that is not there");
        let other = self.other.as_ref().filter(|(at, _)| is_below(dir, at));
        Ok(other.map_or(&self.volume, |(_, volume)| volume).clone())
    }

    fn system_folders(&self) -> Vec<PathBuf> {
        self.system.clone()
    }

    fn personal_folders(&self) -> Vec<(Personal, PathBuf)> {
        self.personal.clone()
    }

    fn synced(&self, dir: &Path) -> bool {
        self.cloud.iter().any(|root| is_below(dir, root))
    }

    fn files(&self) -> &dyn Files {
        &*self.files
    }
}

fn here() -> Platform {
    Platform::this().expect("a system with packages")
}

fn program() -> Asked<'static> {
    Asked {
        kind: Kind::Program,
        platform: here(),
        bytes: 400 << 20,
        largest_file: 179 << 20,
        longest_path: PROGRAM_PATH,
        player_folder: None,
    }
}

fn game_data(player_folder: &Path) -> Asked<'_> {
    let (bytes, largest_file) = (5 << 30, 800 << 20);
    Asked {
        kind: Kind::GameData,
        bytes,
        largest_file,
        longest_path: 101,
        player_folder: Some(player_folder),
        ..program()
    }
}

fn ask(path: &Path) -> Result<Place, Refusal> {
    judge(path, &program(), &Computer::default())
}

fn install(s: &Scratch, dir: &str, how: &str, layout: Layout) {
    s.file(&format!("{dir}/{LAUNCHER}"), b"launcher");
    s.file(&format!("{dir}/install.json"), Install::new(here(), how).bytes());
    let app = if layout == Layout::App { "app/" } else { "" };
    s.file(&format!("{dir}/{app}{}", file_name(GAME)), b"game");
}

#[test]
fn any_other_folder_is_tried_and_accepted() {
    let s = Scratch::new("other");
    let before = s.picture();
    for (dir, holds) in [("empty", Contents::Empty), ("new", Contents::Empty), ("a/b/c", Contents::Empty)] {
        if dir == "empty" {
            s.dir(dir);
        }
        let place = ask(&s.path().join(dir)).unwrap();
        assert_eq!(
            place,
            Place { folder: s.path().join(dir), within: false, holds, warnings: vec![], free: 100 << 30 }
        );
    }
    assert_eq!(before, [""; 0]);
    assert_eq!(s.picture(), ["empty"], "asking leaves nothing behind, no folder and no file");
}

#[test]
fn a_folder_with_other_files_gets_a_folder_of_our_own() {
    let s = Scratch::new("mixed");
    s.file("Games/Other Game/save.dat", b"mine");
    let games = s.path().join("Games");
    let place = ask(&games).unwrap();
    assert_eq!((place.folder, place.within), (games.join(NAME), true));
    assert_eq!(s.picture(), ["Games", "Games/Other Game", "Games/Other Game/save.dat"]);
    s.dir("Games/Project Avalanche");
    assert_eq!(ask(&games).unwrap().holds, Contents::Empty);
    s.file("Games/Project Avalanche/notes.txt", b"mine");
    assert_eq!(ask(&games), Err(Refusal::Taken(games.join(NAME))));
    assert_eq!(ask(&games.join(NAME)).unwrap().folder, games.join(NAME).join(NAME));
    let s = Scratch::new("again");
    s.file("Games/a", b"");
    install(&s, "Games/Project Avalanche", SETUP, Layout::App);
    let place = ask(&s.path().join("Games")).unwrap();
    assert!(place.within && matches!(place.holds, Contents::Ours(_)), "{place:?}");
}

#[test]
fn the_system_and_a_drives_root_are_refused() {
    let s = Scratch::new("system");
    let programs = s.dir("Program Files");
    let computer = Computer { system: vec![programs.clone()], ..Computer::default() };
    for path in [programs.clone(), programs.join("Games"), programs.join("a").join("b")] {
        assert_eq!(judge(&path, &program(), &computer), Err(Refusal::System(programs.clone())), "{path:?}");
    }
    assert!(judge(&s.path().join("Program Files 2"), &program(), &computer).is_ok(), "only the name begins the same");
    let root = s.path().ancestors().last().unwrap();
    assert_eq!(ask(root), Err(Refusal::DriveRoot));
    link(&programs, &s.path().join("games"));
    let through = s.path().join("games").join("ours");
    assert_eq!(judge(&through, &program(), &computer), Err(Refusal::System(programs)));
}

#[test]
fn this_computers_system_folders_are_refused() {
    let machine = crate::machine::Real;
    let folders = machine.system_folders();
    assert!(!folders.is_empty());
    for folder in folders {
        let asked = judge(&folder.join("Project Avalanche"), &program(), &machine);
        assert!(matches!(asked, Err(Refusal::System(_))), "{}: {asked:?}", folder.display());
    }
}

#[test]
fn the_leftovers_of_a_cut_trial_go() {
    let s = Scratch::new("leftovers");
    s.file("PA/.avalanche-trial-0", b"the player's");
    s.file("PA/.avalanche-trial-1", TRIAL);
    s.file("PA/.avalanche-trial-1.partial", b"a tri");
    s.file("PA/.avalanche-trial-2", TRIAL);
    tried_in(&s.path().join("PA"), &Disk).unwrap();
    assert_eq!(s.picture(), ["PA", "PA/.avalanche-trial-0"]);
    assert_eq!(fs::read(s.path().join("PA/.avalanche-trial-0")).unwrap(), b"the player's");
}

#[test]
fn a_folder_that_cannot_be_written_is_refused() {
    struct Closed(u8);
    impl Files for Closed {
        fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
            if self.0 == 1 { Err(io::ErrorKind::PermissionDenied.into()) } else { Disk.move_new(from, to) }
        }
        fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            if self.0 == 0 { Err(io::ErrorKind::PermissionDenied.into()) } else { Disk.write(path, bytes) }
        }
        fn remove(&self, path: &Path) -> io::Result<()> {
            Disk.remove(path)?;
            if self.0 == 2 { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(()) }
        }
        fn move_over(&self, _: &Path, _: &Path) -> io::Result<()> {
            unreachable!()
        }
        fn copy_new(&self, _: &Path, _: &Path) -> io::Result<()> {
            unreachable!()
        }
        fn make_folder(&self, _: &Path) -> io::Result<()> {
            unreachable!()
        }
        fn remove_folder(&self, _: &Path) -> io::Result<bool> {
            unreachable!()
        }
        fn runs(&self, _: &Path) -> bool {
            false
        }
        fn held(&self, _: &io::Error) -> bool {
            false
        }
    }
    let s = Scratch::new("closed");
    let games = s.path().join("Games");
    for step in 0..3 {
        let computer = Computer { files: Box::new(Closed(step)), ..Computer::default() };
        let asked = judge(&games, &program(), &computer);
        assert!(
            matches!(&asked, Err(Refusal::NotWritable(at, io::ErrorKind::PermissionDenied, _)) if *at == games),
            "step {step}: {asked:?}"
        );
        assert_eq!(s.picture(), [""; 0], "step {step} leaves nothing");
    }
}

#[cfg(unix)]
#[test]
fn a_folder_closed_by_its_rights_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let s = Scratch::new("rights");
    let closed = s.dir("closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o555)).unwrap();
    let opens = fs::write(closed.join("a"), b"").is_ok();
    let asked = [ask(&closed), ask(&closed.join("new"))];
    let left = s.picture();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    if opens {
        return;
    }
    for asked in asked {
        assert!(matches!(asked, Err(Refusal::NotWritable(_, io::ErrorKind::PermissionDenied, _))), "{asked:?}");
    }
    assert_eq!(left, ["closed"]);
}

#[test]
fn a_network_drive_is_refused() {
    let s = Scratch::new("network");
    let far = s.path().join("far");
    let computer = Computer { far: vec![far.clone()], ..Computer::default() };
    assert_eq!(judge(&far.join("Games"), &program(), &computer), Err(Refusal::Network));
    s.dir("share");
    link(&s.path().join("share"), &s.path().join("near"));
    let volume = Volume { drive: Drive::Network, ..DISK };
    let computer = Computer { other: Some((s.path().join("share"), volume)), ..Computer::default() };
    assert_eq!(judge(&s.path().join("near").join("a"), &program(), &computer), Err(Refusal::Network));
    assert!(judge(&s.path().join("a"), &program(), &computer).is_ok());
}

#[test]
fn a_cloud_the_desktop_and_the_documents_are_warned_about() {
    let s = Scratch::new("personal");
    let (cloud, desktop, documents) = (s.dir("Wolke"), s.dir("Wolke/Schreibtisch"), s.dir("Dokumente"));
    let computer = Computer {
        cloud: vec![cloud.clone()],
        personal: vec![(Personal::Desktop, desktop.clone()), (Personal::Documents, documents.clone())],
        ..Computer::default()
    };
    let ask = |path: &Path| judge(path, &program(), &computer).unwrap().warnings;
    assert_eq!(ask(&cloud.join("a")), [Warning::Synced]);
    assert_eq!(ask(&desktop.join("a")), [Warning::Synced, Warning::Personal(Personal::Desktop)]);
    assert_eq!(ask(&documents), [Warning::Personal(Personal::Documents)]);
    assert_eq!(ask(&s.path().join("OneDrive")), []);
    link(&cloud, &s.path().join("Games"));
    assert_eq!(ask(&s.path().join("Games").join("a")), [Warning::Synced], "a link into it is in it");
    assert!(
        [Warning::Synced, Warning::Personal(Personal::Desktop), Warning::Memory].into_iter().all(Warning::is_strong)
    );
    assert!([Warning::Removable, Warning::Plain(FileSystem::ExFat)].into_iter().all(|w| !w.is_strong()));
}

#[test]
fn a_stick_and_its_file_systems() {
    let s = Scratch::new("stick");
    let on = |drive, kind, largest_file| {
        let volume = Volume { drive, kind, keeps_rights: kind == FileSystem::Other, ..DISK };
        let asked = Asked { largest_file, ..program() };
        judge(&s.path().join("a"), &asked, &Computer { volume, ..Computer::default() }).map(|place| place.warnings)
    };
    let four = 4u64 << 30;
    assert_eq!(on(Drive::Removable, FileSystem::Other, four), Ok(vec![Warning::Removable]));
    assert_eq!(
        on(Drive::Removable, FileSystem::ExFat, four),
        Ok(vec![Warning::Removable, Warning::Plain(FileSystem::ExFat)])
    );
    assert_eq!(on(Drive::Fixed, FileSystem::Fat32, four - 1), Ok(vec![Warning::Plain(FileSystem::Fat32)]));
    assert_eq!(on(Drive::Fixed, FileSystem::Fat32, four), Err(Refusal::FileTooLarge), "4 GiB is one byte too many");
    assert_eq!(on(Drive::Memory, FileSystem::Other, 1), Ok(vec![Warning::Memory]));
}

#[test]
fn a_folder_where_no_program_starts() {
    let s = Scratch::new("noexec");
    let volume = Volume { starts_programs: false, ..DISK };
    let computer = Computer { volume, ..Computer::default() };
    assert_eq!(judge(&s.path().join("a"), &program(), &computer), Err(Refusal::NoPrograms));
    assert!(judge(&s.path().join("a"), &game_data(&s.path().join("player")), &computer).is_ok());
}

#[test]
fn the_space_is_counted() {
    let s = Scratch::new("space");
    let with = |free| Computer { volume: Volume { free, ..DISK }, ..Computer::default() };
    let needed = program().bytes;
    let dir = s.path().join("a");
    assert!(judge(&dir, &program(), &with(needed)).is_ok());
    assert_eq!(judge(&dir, &program(), &with(needed - 1)), Err(Refusal::NoSpace { needed, free: needed - 1 }));
    install(&s, "a", SETUP, Layout::App);
    s.file("a/app/b/c", vec![0; 1000]);
    s.file("a/update/kept/216/app/d", vec![0; 500]);
    s.file("a/GameData/big", vec![0; 4000]);
    let back = 1500 + b"game".len() as u64;
    assert!(judge(&dir, &program(), &with(needed - back)).is_ok());
    assert!(judge(&dir, &program(), &with(needed - back - 1)).is_err());
}

#[test]
fn the_longest_path_must_fit() {
    let s = Scratch::new("long");
    let most = LONGEST - 1 - PROGRAM_PATH;
    let mut dir = s.path().to_path_buf();
    while units(dir.as_os_str()) + 51 < most {
        dir.push("f".repeat(50));
    }
    let left = most - units(dir.as_os_str()) - 1;
    assert!(ask(&dir.join("g".repeat(left))).is_ok(), "{most} characters");
    assert_eq!(ask(&dir.join("g".repeat(left + 1))), Err(Refusal::TooLong(1)));
    let dir = dir.join("h".repeat(left.saturating_sub(4).max(1)));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a"), b"").unwrap();
    assert!(matches!(ask(&dir), Err(Refusal::TooLong(_))));
}

#[test]
fn an_install_of_ours_is_found_again() {
    let s = Scratch::new("ours");
    let found = |dir: &str| match ask(&s.path().join(dir)) {
        Ok(Place { holds: Contents::Ours(ours), within: false, .. }) => {
            Ok((ours.layout, ours.install.as_ref().and_then(|i| i.how().map(str::to_owned)), ours.portable))
        }
        other => Err(format!("{other:?}")),
    };
    install(&s, "setup", SETUP, Layout::App);
    assert_eq!(found("setup"), Ok((Layout::App, Some(SETUP.into()), false)));
    s.file("cut/install.json", Install::new(here(), SETUP).bytes());
    assert_eq!(found("cut"), Ok((Layout::App, Some(SETUP.into()), false)));
    s.file(&format!("old/{LAUNCHER}"), b"");
    s.file(&format!("old/{}", file_name(GAME)), b"");
    s.file("old/holiday.png", b"mine");
    assert_eq!(found("old"), Ok((Layout::Flat, None, false)));
    s.file(&format!("old/{}", file_name("ssx-assets")), b"");
    let Ok(Place { holds: Contents::Ours(mut old), .. }) = ask(&s.path().join("old")) else { panic!() };
    assert_eq!((old.has("server"), old.has("tools"), old.has("other")), (false, true, false));
    let mut said = Install::new(here(), SETUP);
    said.set_parts(&[("server".to_owned(), true), ("tools".to_owned(), false)].into());
    old.install = Some(said);
    assert_eq!((old.has("server"), old.has("tools")), (true, false));
    s.file(&format!("portable/{LAUNCHER}"), b"");
    s.file(&format!("portable/app/{}", file_name(GAME)), b"");
    s.file("portable/portable.txt", b"");
    assert_eq!(found("portable"), Ok((Layout::App, None, true)));
    install(&s, "half", PORTABLE, Layout::Flat);
    s.file("half/app/fonts/a.ttf", b"");
    s.file("half/update/journal", b"{}");
    assert_eq!(found("half"), Ok((Layout::App, Some(PORTABLE.into()), false)));
    s.file("damaged/install.json", b"{ \"format\": 1, ");
    s.file(&format!("damaged/{LAUNCHER}"), b"");
    s.file(&format!("damaged/app/{}", file_name(GAME)), b"");
    assert_eq!(found("damaged"), Ok((Layout::App, None, false)));
}

#[test]
fn a_foreign_app_folder_keeps_a_folder_from_being_ours() {
    let s = Scratch::new("downloads");
    install(&s, "Downloads", PORTABLE, Layout::Flat);
    s.file("Downloads/app/thesis.docx", b"mine");
    let downloads = s.path().join("Downloads");
    let place = ask(&downloads);
    assert_eq!(place.clone().map(|p| p.within), Ok(true), "{place:?}");
    assert!(downloads.join("app").join("thesis.docx").is_file());
}

#[test]
fn another_programs_install_json_is_not_ours() {
    let s = Scratch::new("foreign");
    for (dir, text) in [("a", &b"{\"format\":1,\"product\":\"other\"}"[..]), ("b", b"[]"), ("c", b"\xff"), ("d", b"")] {
        s.file(&format!("{dir}/install.json"), text);
        assert!(ask(&s.path().join(dir)).unwrap().within, "{dir}");
    }
    s.dir("e/install.json");
    assert!(ask(&s.path().join("e")).unwrap().within);
}

#[test]
fn an_install_that_is_not_ours_to_change() {
    let s = Scratch::new("untouchable");
    let why = |dir: &str| match ask(&s.path().join(dir)) {
        Err(Refusal::Untouchable(at, why)) if at == s.path().join(dir) => why,
        other => panic!("{dir}: {other:?}"),
    };
    install(&s, "recomp", PORTABLE, Layout::Flat);
    s.dir("recomp/recompdata");
    assert_eq!(why("recomp"), Untouchable::RecompLauncher);
    let other = if here() == Platform::WindowsX64 { Platform::LinuxX64 } else { Platform::WindowsX64 };
    s.file("linux/install.json", Install::new(other, SETUP).bytes());
    assert_eq!(why("linux"), Untouchable::OtherSystem);
    s.file("later/install.json", b"{\"format\":2,\"product\":\"project-avalanche\"}");
    assert_eq!(why("later"), Untouchable::Newer);
    s.file("theirs/install.json", b"{\"format\":2,\"product\":\"other\"}");
    assert!(ask(&s.path().join("theirs")).unwrap().within);
}

#[test]
fn nothing_goes_into_an_install_or_the_players_folder() {
    let s = Scratch::new("inside");
    install(&s, "Project Avalanche", SETUP, Layout::App);
    let root = s.path().join("Project Avalanche");
    for dir in ["app", "update", "GameData", "new", "app/a/b"] {
        let asked = ask(&dir.split('/').fold(root.clone(), |at, name| at.join(name)));
        assert_eq!(asked, Err(Refusal::InsideInstall(root.clone())), "{dir}");
    }
    let player = s.dir("player");
    let asked = Asked { player_folder: Some(&player), ..program() };
    for dir in [player.clone(), player.join("Profiles")] {
        let asked = judge(&dir, &asked, &Computer::default());
        assert_eq!(asked, Err(Refusal::InsidePlayerFolder(player.clone())), "{dir:?}");
    }
}

#[test]
fn where_the_game_data_may_go() {
    let s = Scratch::new("data");
    install(&s, "Project Avalanche", SETUP, Layout::App);
    let (root, player) = (s.path().join("Project Avalanche"), s.path().join("player"));
    let ask = |path: &Path| judge(path, &game_data(&player), &Computer::default());
    let beside = root.join("GameData");
    assert_eq!(ask(&beside).map(|p| (p.folder, p.within)), Ok((beside.clone(), false)));
    assert_eq!(
        ask(&root).map(|p| (p.folder, p.within)),
        Ok((beside, true)),
        "the install folder itself means beside it"
    );
    assert_eq!(ask(&player.join("GameData")).map(|p| p.folder), Ok(player.join("GameData")));
    assert_eq!(ask(&player).map(|p| p.folder), Ok(player.join("GameData")), "also while it is empty");
    for dir in [root.join("app"), root.join("app").join("GameData"), root.join("update").join("a"), root.join("other")]
    {
        assert_eq!(ask(&dir), Err(Refusal::InsideInstall(root.clone())), "{dir:?}");
    }
    assert_eq!(ask(&player.join("Mods")), Err(Refusal::InsidePlayerFolder(player.clone())));
    s.file("disk/ssx/setup.json", br#"{"format":2,"finished":{},"complete":true}"#);
    let there = ask(&s.path().join("disk").join("ssx")).unwrap();
    assert_eq!((there.holds, there.within), (Contents::GameDataOnly, false));
    s.file("left/GameData/setup.json", br#"{"format":2,"finished":{},"complete":true}"#);
    let left = judge(&s.path().join("left"), &program(), &Computer::default()).unwrap();
    assert_eq!((left.holds, left.within), (Contents::GameDataOnly, false));
    s.file("left/notes.txt", b"mine");
    assert!(judge(&s.path().join("left"), &program(), &Computer::default()).unwrap().within);
}

#[test]
fn links_are_resolved_first() {
    let s = Scratch::new("links");
    let real = s.dir("disk/games");
    link(&real, &s.path().join("games"));
    let place = ask(&s.path().join("games").join("ours")).unwrap();
    assert_eq!(place.folder, real.join("ours"), "what was judged is what is used");
    let gone = s.dir("gone");
    link(&gone, &s.path().join("nowhere"));
    fs::remove_dir(&gone).unwrap();
    assert_eq!(ask(&s.path().join("nowhere").join("a")), Err(Refusal::NotAFolder(s.path().join("nowhere"))));
    let file = s.file("file", b"");
    assert_eq!(ask(&file), Err(Refusal::NotAFolder(file.clone())));
    assert_eq!(ask(&file.join("a").join("b")), Err(Refusal::NotAFolder(file)));
}

#[test]
fn a_link_that_leads_round_is_refused() {
    let s = Scratch::new("round");
    link(&s.path().join("b"), &s.path().join("a"));
    link(&s.path().join("a"), &s.path().join("b"));
    let asked = ask(&s.path().join("a").join("c"));
    assert_eq!(asked, Err(Refusal::NotAFolder(s.path().join("a"))));
}

#[test]
fn hostile_paths_are_answered() {
    let s = Scratch::new("hostile");
    let long = "x".repeat(40_000);
    let deep = "a/".repeat(3_000);
    let texts = [
        "",
        " ",
        ".",
        "..",
        "/",
        "//",
        "///",
        "\\",
        "C:",
        "C:\\",
        "C:a",
        "~",
        "~/Games",
        "a/../b",
        "/..",
        "/a/../b",
        "/a/./../b",
        "\0",
        "/a\0b",
        "/\n",
        "/\u{202e}",
        "\\\\server",
        "\\\\server\\share",
        "\\\\server\\share\\a",
        "\\\\?\\C:\\a",
        "\\\\?\\UNC\\s\\s\\a",
        "\\\\.\\C:",
        "\\\\.\\PhysicalDrive0\\a",
        "\\\\?\\GLOBALROOT\\a",
        "file:///C:/a",
        "%TEMP%\\a",
        "$HOME/a",
        "C:\\con\\a",
        "C:\\a:b",
        "C:\\a\\NUL.txt",
        "C:\\a.",
        "C:\\a \\b",
        "C:\\a?",
        "1:\\a",
        &long,
        &deep,
    ];
    for text in texts {
        let _ = ask(Path::new(text));
        let _ = ask(&s.path().join(text.replace(['/', '\0'], "")));
    }
    let mut bytes = 0x9e37_79b9_u32;
    for round in 0..2_000 {
        let mut next = || {
            bytes ^= bytes << 13;
            bytes ^= bytes >> 17;
            bytes ^= bytes << 5;
            bytes
        };
        let length = next() % 24;
        let name: String = (0..length).filter_map(|_| char::from_u32(next() % 0x2_0000)).collect();
        let path = s.path().join(&name).join("a");
        if round % 100 == 0 {
            let _ = ask(&path);
        }
        let _ = by_name(&path).and_then(|()| resolve(&path));
    }
    assert_eq!(s.picture(), [""; 0]);
    let whole = |path: &str| ask(Path::new(path));
    for path in ["", ".", "..", "a", "a/b", "~/Games"] {
        assert_eq!(whole(path), Err(Refusal::NotWhole), "{path:?}");
    }
    let up = s.path().join("a").join("..").join("b");
    assert_eq!(ask(&up), Err(Refusal::NotWhole));
}

#[cfg(unix)]
#[test]
fn a_name_that_is_no_text_is_a_name() {
    use std::os::unix::ffi::OsStrExt as _;
    let s = Scratch::new("bytes");
    let dir = s.path().join(OsStr::from_bytes(b"\xff\xfeGames"));
    assert_eq!(ask(&dir).unwrap().folder, dir);
    assert!(matches!(ask(Path::new("/a\0b")), Err(Refusal::BadName(_))));
    assert!(matches!(ask(&s.path().join("x".repeat(256))), Err(Refusal::BadName(_))));
}

#[cfg(windows)]
#[test]
fn windows_names_are_judged_before_the_disk_is_asked() {
    let whole = |path: &str| ask(Path::new(path));
    for path in ["C:", "C:a", r"\a", r"\\.\C:\a", r"\\.\PhysicalDrive0\a", r"\\?\GLOBALROOT\a", "file:///C:/a"] {
        let asked = whole(path);
        assert!(
            matches!(asked, Err(Refusal::NotWhole | Refusal::BadName(_) | Refusal::DriveRoot)),
            "{path}: {asked:?}"
        );
    }
    assert_eq!(whole(r"C:\"), Err(Refusal::DriveRoot));
    for path in [r"\\server\share", r"\\server\share\a", r"\\?\UNC\server\share\a", "//server/share/a"] {
        assert_eq!(whole(path), Err(Refusal::Network), "{path}");
    }
    for name in
        ["con", "Aux.txt", "NUL .x", "com1", "LPT\u{b9}", "a.", "a ", "a:b", "a?", "a*", "a|b", "a<", "a\"", "a\tb"]
    {
        let asked = whole(&format!(r"C:\{name}\b"));
        assert_eq!(asked, Err(Refusal::BadName(name.into())), "{name:?}");
    }
    for name in ["com", "com10", "console", "a.b", "\u{dc}bung \u{96ea}", "-a", ".a"] {
        assert!(is_a_name(name.as_ref()), "{name}");
    }
    let gone = (b'D'..=b'Y').map(|l| format!(r"{}:\", char::from(l))).find(|root| !Path::new(root).exists());
    let gone = PathBuf::from(gone.expect("a letter without a drive"));
    assert_eq!(ask(&gone.join("a")), Err(Refusal::NoDrive(gone)));
}

#[cfg(windows)]
#[test]
fn a_folder_has_one_name_whatever_is_typed() {
    let s = Scratch::new("case");
    let programs = s.dir("Program Files");
    let computer = Computer { system: vec![programs.clone()], ..Computer::default() };
    let typed = s.path().join("PROGRAM files").join("a");
    assert_eq!(judge(&typed, &program(), &computer), Err(Refusal::System(programs)));
    assert!(is_below(Path::new(r"c:\\games\A"), Path::new(r"C:\Games")));
    assert!(!is_below(Path::new(r"C:\Games2"), Path::new(r"C:\Games")));
}

#[test]
fn this_computer_accepts_a_folder_of_its_own() {
    let s = Scratch::new("real \u{dc}bung \u{96ea}");
    let asked = Asked { bytes: 1, ..program() };
    let place = judge(&s.path().join("Spiele"), &asked, &crate::machine::Real);
    if place == Err(Refusal::NoPrograms) {
        return;
    }
    let place = place.unwrap();
    assert_eq!(place.folder, s.path().join("Spiele"));
    assert!(place.free > 0 && s.picture().is_empty());
}
