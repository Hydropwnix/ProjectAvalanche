use std::path::{Path, PathBuf};

use ssx_content::ContentId;
use ssx_content::manifest::{Files, Scripts};
use ssx_content::profile_state::{ModState, StateValue, state_path};
use ssx_content::succession::{app_pending, profile_pending, read_pending};
use ssx_script::host::game::files::FilesRoots;
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};

use super::plan::{self, Places};

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ssx-bevy-succession-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("app")).unwrap();
        Dir(p)
    }

    fn places(&self) -> Places {
        Places::new(self.0.join("app"), self.0.join("slot.sav"))
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn package(&self, name: &str, replaces: &[&str]) {
        let list: Vec<String> = replaces.iter().map(|r| format!("{r:?}")).collect();
        let replaces = if list.is_empty() { String::new() } else { format!("replaces = [{}]\n", list.join(", ")) };
        let toml = format!(
            "[resource]\nname = {name:?}\nversion = \"1.0.0\"\ntitle = \"{name} title\"\nauthors = [\"t\"]\n\
             description = \"d\"\napi = 2\n{replaces}"
        );
        self.write(&format!("app/Mods/{name}/resource.toml"), toml.as_bytes());
    }

    fn enabled(&self, on: &[(&str, bool)]) {
        let body: String =
            on.iter().map(|(f, e)| format!("[[mods]]\nfolder = {f:?}\nenabled = {e}\n")).collect::<Vec<_>>().join("");
        self.write("app/mods.toml", format!("format = 1\n{body}").as_bytes());
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn id(s: &str) -> ContentId {
    ContentId::parse(s).unwrap()
}

fn listed(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn three_packages_merged_on_yes_nothing_on_no() {
    let d = Dir::new("merge");
    for old in ["old_a", "old_b", "old_c"] {
        d.package(old, &[]);
    }
    d.package("merged", &["old_a", "old_b", "old_c", "gone"]);
    d.package("bystander", &[]);
    d.enabled(&[("old_a", true), ("old_b", true), ("old_c", false), ("merged", true), ("bystander", true)]);
    d.write("app/ModFiles/old_a/image/cover.png", b"a");
    d.write("app/ModFiles/old_c/audio/song.ogg", b"c");
    let mut st = ModState::default();
    assert!(st.set(&id("old_b:board/neon"), "owned", StateValue::Bool(true)));
    assert!(st.set(&id("ssx:character/elise"), "board", StateValue::Text("old_b:board/neon".into())));
    st.write_file(&state_path(&d.0.join("slot.sav"))).unwrap();
    let places = d.places();
    let mounted = vec!["merged".to_string(), "bystander".to_string()];
    let offers = plan::offers(&places, &mounted);
    assert_eq!(offers.len(), 1);
    let o = &offers[0];
    assert_eq!((o.new.name.as_str(), o.new.title.as_str()), ("merged", "merged title"));
    let olds: Vec<&str> = o.olds.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(olds, ["old_a", "old_b", "old_c"], "a package not installed is never read");
    assert_eq!((o.moves.files, o.moves.entries, o.moves.stored, o.refused.as_deref()), (2, 1, 0, None));
    let before = (listed(&d.0.join("app/ModFiles")), std::fs::read(d.0.join("app/mods.toml")).unwrap());
    assert_eq!(plan::offers(&places, &mounted), offers, "offered again: nothing changed");
    assert_eq!(before.0, ["old_a", "old_c"]);
    let olds: Vec<String> = olds.iter().map(|s| s.to_string()).collect();
    plan::accept(&places, &mounted, "merged", &olds).unwrap();
    let list = std::fs::read_to_string(d.0.join("app/mods.toml")).unwrap();
    assert_eq!(list.matches("enabled = false").count(), 3, "{list}");
    assert_eq!(read_pending(&app_pending(&d.0.join("app"))).unwrap().len(), 1);
    assert_eq!(read_pending(&profile_pending(&d.0.join("slot.sav"))).unwrap().len(), 1);
    assert!(plan::offers(&places, &mounted).is_empty(), "pending: not asked again");
    assert_eq!(listed(&d.0.join("app/ModFiles/old_a/image")), ["cover.png"], "nothing moves before the next start");
    let lines = plan::carry_out(&places);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].ends_with("(the app's part): 2 files, 0 stored values moved; 0 stay"), "{lines:?}");
    assert!(lines[1].contains("0 profile values, 1 entries, 0 items and 1 values naming them moved"), "{lines:?}");
    assert_eq!(listed(&d.0.join("app/ModFiles/merged/image")), ["cover.png"]);
    assert_eq!(listed(&d.0.join("app/ModFiles/merged/audio")), ["song.ogg"]);
    let st = ModState::read_file(&state_path(&d.0.join("slot.sav"))).unwrap().unwrap();
    assert_eq!(st.text(&id("ssx:character/elise"), "board"), Some("merged:board/neon"));
    assert!(!app_pending(&d.0.join("app")).exists() && !profile_pending(&d.0.join("slot.sav")).exists());
    assert!(plan::offers(&places, &mounted).is_empty(), "nothing left to move and the olds are off");
    assert!(plan::carry_out(&places).is_empty());
}

#[test]
fn collisions_and_strangers_are_refused() {
    let d = Dir::new("refuse");
    d.package("old_a", &[]);
    d.package("merged", &["old_a"]);
    d.package("claimer", &["merged"]);
    d.enabled(&[("old_a", true), ("merged", true), ("claimer", false)]);
    d.write("app/ModFiles/old_a/image/logo.png", b"a");
    d.write("app/ModFiles/merged/image/logo.jpg", b"m");
    let places = d.places();
    let offers = plan::offers(&places, &["merged".to_string()]);
    assert_eq!(
        offers[0].refused.as_deref(),
        Some("old_a:user/image/logo and merged:user/image/logo would be one file")
    );
    let refused = plan::accept(&places, &["merged".to_string()], "merged", &["old_a".to_string()]);
    assert_eq!(refused, Err("old_a:user/image/logo and merged:user/image/logo would be one file".to_string()));
    assert!(!app_pending(&d.0.join("app")).exists(), "nothing kept");
    assert!(plan::offers(&places, &[]).is_empty(), "claimer is not mounted: it succeeds nothing");
    let stranger = plan::accept(&places, &["merged".to_string()], "merged", &["claimer".to_string()]);
    assert_eq!(stranger, Err("claimer is no longer installed or replaced".to_string()));
    assert_eq!(listed(&d.0.join("app/ModFiles")), ["merged", "old_a"]);
}

fn run_script(d: &Dir, side: Side, package: &str, src: &str) -> Vec<String> {
    let data = d.0.join("app/ScriptData");
    let root = data.join(if side == Side::Server { "local-server" } else { "local" });
    std::fs::create_dir_all(&root).unwrap();
    let mut c = HostConfig::new(side);
    c.storage_root = Some(root);
    let h = ScriptHost::new(c).unwrap();
    let profile = crate::script::PlayedSave(d.0.join("slot.sav")).scripts_folder();
    h.set_files(FilesRoots { user: Some(d.0.join("app/ModFiles")), profile: Some(profile) });
    let (list, file) = match side {
        Side::Server => (Scripts { server: vec!["server/*.luau".into()], ..Scripts::default() }, "server/main.luau"),
        Side::Client => (Scripts { client: vec!["client/*.luau".into()], ..Scripts::default() }, "client/main.luau"),
    };
    let limits = HostConfig::new(side).limits;
    let sources = [(file.to_string(), src.to_string())];
    let mut p =
        PackageScripts::from_memory(package, side, &list, &Files::default(), toml::Table::new(), &sources, &limits)
            .unwrap();
    p.api = 2;
    h.start(p).unwrap();
    let out = h.take_output(package).map(|o| o.lines).unwrap_or_default();
    assert!(h.stop(package, "the test's run ended"));
    drop(h);
    out
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if p.is_dir() {
                out.push((format!("{rel}/"), Vec::new()));
                todo.push(p);
            } else {
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn copy_tree(from: &Path, to: &Path) {
    for (rel, bytes) in tree(from) {
        match rel.strip_suffix('/') {
            Some(dir) => std::fs::create_dir_all(to.join(dir)).unwrap(),
            None => std::fs::write(to.join(&rel), bytes).unwrap(),
        }
    }
}

fn merging(tag: &str) -> Dir {
    let d = Dir::new(tag);
    for old in ["old_a", "old_b", "old_c"] {
        d.package(old, &[]);
    }
    d.package("merged", &["old_a", "old_b", "old_c"]);
    d.enabled(&[("old_a", true), ("old_b", true), ("old_c", true), ("merged", true)]);
    d.write("app/ModFiles/old_a/image/cover.png", b"a");
    d.write("app/ModFiles/old_c/audio/song.ogg", b"c");
    let set = "storage.set('best_' .. ID, VALUE) storage.setProfile('runs_' .. ID, VALUE + 1)";
    for (old, id, value) in [("old_a", "a", 101), ("old_b", "b", 202), ("merged", "own", 1)] {
        let src = format!("local ID, VALUE = '{id}', {value} {set}");
        assert!(run_script(&d, Side::Client, old, &src).is_empty());
    }
    for (old, value) in [("old_a", 11), ("old_c", 33), ("merged", 1)] {
        assert!(run_script(&d, Side::Server, old, &format!("storage.set('srv_{old}', {value})")).is_empty());
    }
    let mut st = ModState::default();
    assert!(st.set(&id("old_b:board/neon"), "owned", StateValue::Bool(true)));
    assert!(st.set(&id("ssx:character/elise"), "board", StateValue::Text("old_b:board/neon".into())));
    st.write_file(&state_path(&d.0.join("slot.sav"))).unwrap();
    let olds = ["old_a", "old_b", "old_c"].map(String::from);
    plan::accept(&d.places(), &["merged".to_string()], "merged", &olds).unwrap();
    d
}

#[test]
fn a_move_cut_after_any_write_is_finished_at_the_next_start() {
    let base = merging("cut-base");
    let whole = Dir::new("cut-whole");
    copy_tree(&base.0, &whole.0);
    let mut count = 0usize;
    let mut lines = Vec::new();
    assert!(plan::carry_out_steps(&whole.places(), &mut lines, &mut || {
        count += 1;
        true
    }));
    assert_eq!(count, 2 + 3 + 3 + 3 + 1 + 2, "{lines:?}");
    assert!(lines[0].ends_with("(the app's part): 2 files, 4 stored values moved; 0 stay"), "{lines:?}");
    assert!(lines[1].ends_with("2 profile values, 1 entries, 0 items and 1 values naming them moved"), "{lines:?}");
    let end = tree(&whole.0);
    for cut in 0..count {
        let d = Dir::new(&format!("cut{cut}"));
        copy_tree(&base.0, &d.0);
        let mut done = 0usize;
        let mut cut_lines = Vec::new();
        let ended = plan::carry_out_steps(&d.places(), &mut cut_lines, &mut || {
            done += 1;
            done <= cut
        });
        assert!(!ended, "cut after {cut}");
        assert!(app_pending(&d.0.join("app")).exists() || profile_pending(&d.0.join("slot.sav")).exists());
        let next = plan::carry_out(&d.places());
        assert!(next.iter().all(|l| !l.contains("not carried out") && !l.contains("dropped")), "{cut}: {next:?}");
        assert_eq!(tree(&d.0), end, "cut after {cut} write(s): {next:?}");
    }
    let get = "print(storage.get('best_a'), storage.get('best_b'), storage.get('best_own'), \
               storage.getProfile('runs_a'), storage.getProfile('runs_b'), storage.getProfile('runs_own'))";
    assert_eq!(run_script(&whole, Side::Client, "merged", get), ["101\t202\t1\t102\t203\t2"]);
    for old in ["old_a", "old_b", "old_c"] {
        assert_eq!(run_script(&whole, Side::Client, old, get), ["nil\tnil\tnil\tnil\tnil\tnil"], "{old}");
    }
    let srv = "print(storage.get('srv_old_a'), storage.get('srv_old_c'), storage.get('srv_merged'))";
    assert_eq!(run_script(&whole, Side::Server, "merged", srv), ["11\t33\t1"]);
    assert_eq!(run_script(&whole, Side::Server, "old_a", srv), ["nil\tnil\tnil"]);
    assert_eq!(listed(&whole.0.join("app/ModFiles/merged/image")), ["cover.png"]);
    assert_eq!(listed(&whole.0.join("app/ModFiles/merged/audio")), ["song.ogg"]);
    let st = ModState::read_file(&state_path(&whole.0.join("slot.sav"))).unwrap().unwrap();
    assert_eq!(st.text(&id("ssx:character/elise"), "board"), Some("merged:board/neon"));
}

#[test]
fn a_yes_cut_before_the_move_was_kept_is_asked_again() {
    let d = Dir::new("yes-cut");
    d.package("old_a", &[]);
    d.package("merged", &["old_a"]);
    d.enabled(&[("old_a", false), ("merged", true)]);
    d.write("app/ModFiles/old_a/image/cover.png", b"a");
    let places = d.places();
    assert!(plan::carry_out(&places).is_empty(), "nothing pending: nothing moves");
    let offers = plan::offers(&places, &["merged".to_string()]);
    assert_eq!(offers.len(), 1);
    assert_eq!((offers[0].moves.files, offers[0].refused.as_deref()), (1, None));
    assert_eq!(listed(&d.0.join("app/ModFiles/old_a/image")), ["cover.png"]);
}
