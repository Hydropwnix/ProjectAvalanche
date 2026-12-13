use std::path::{Path, PathBuf};
use std::time::Duration;

use ssx_content::policy::ClientScripts;

use super::super::*;

const PROBE: &str = "print('powers', type(career.setCredits), type(rules), type(items))";

fn package(dir: &Path, name: &str, permissions: &str) -> PathBuf {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join("client")).unwrap();
    let manifest = format!(
        "[resource]\nname = \"{name}\"\nversion = \"1.0.0\"\napi = 2\n[scripts]\nclient = [\"client/*.luau\"]\n\
         [permissions]\n{permissions}\n"
    );
    std::fs::write(root.join("resource.toml"), manifest).unwrap();
    std::fs::write(root.join("client/main.luau"), PROBE).unwrap();
    root
}

fn step(word: Word, ask: &mut dyn FnMut(Job)) {
    ask(Job::Clients(word));
    ask(Job::Frame(Box::default(), None));
    ask(Job::Frame(Box::default(), None));
}

#[test]
fn career_and_rules_follow_the_session() {
    let dir = std::env::temp_dir().join(format!("ssx-script-single-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let start = Start {
        big_root: dir.join("no-disc"),
        packages: vec![package(&dir, "cheat", "career = true\nrules = true"), package(&dir, "plain", "")],
        dev: None,
        storage: dir.join("storage"),
        book: Default::default(),
        server_packages: Vec::new(),
        server_storage: dir.join("server-storage"),
        files: Default::default(),
    };
    let (tx, rx, done) = spawn(start);
    let mut lines: Vec<String> = Vec::new();
    let mut ask = |job: Job| {
        tx.send(job).unwrap();
        let out = rx.recv_timeout(Duration::from_secs(60)).expect("the host answers");
        lines.extend(out.lines.iter().map(|(_, l)| l.clone()));
    };
    step(None, &mut ask);
    step(Some((4, ClientScripts::Pending)), &mut ask);
    step(Some((4, ClientScripts::Allowed)), &mut ask);
    step(None, &mut ask);
    tx.send(Job::Shutdown).unwrap();
    done.recv_timeout(Duration::from_secs(10)).expect("the host goes away");
    let _ = std::fs::remove_dir_all(&dir);
    let of = |name: &str| -> Vec<&str> {
        let tag = format!("[{name}] powers");
        lines
            .iter()
            .filter(|l| l.contains(&tag))
            .map(|l| l.rsplit_once(r"powers\t").map_or("", |(_, r)| r.trim()))
            .collect()
    };
    let (on, off) = (r"function\ttable\ttable", r"nil\tnil\tnil");
    assert_eq!(of("cheat"), [on, off, on], "{lines:#?}");
    assert_eq!(of("plain"), [off], "started once: {lines:#?}");
    let again = lines.iter().filter(|l| l.contains("cheat started again")).count();
    assert_eq!(again, 2, "{lines:#?}");
}

#[test]
fn view_follows_the_sessions_client_mods() {
    use ssx_content::policy::ClientMods;
    let dir = std::env::temp_dir().join(format!("ssx-script-view-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let probe =
        |root: &Path| std::fs::write(root.join("client/main.luau"), "print('light', type(place.light))").unwrap();
    let lamp = package(&dir, "lamp", "view = true");
    let plain = package(&dir, "plain", "");
    probe(&lamp);
    probe(&plain);
    let start = Start {
        big_root: dir.join("no-disc"),
        packages: vec![lamp, plain],
        dev: None,
        storage: dir.join("storage"),
        book: Default::default(),
        server_packages: Vec::new(),
        server_storage: dir.join("server-storage"),
        files: Default::default(),
    };
    let content = GameContent::of(&start.big_root);
    let (tx, rx, done) = spawn(start);
    let mut lines: Vec<String> = Vec::new();
    let mut ask = |job: Job| {
        tx.send(job).unwrap();
        let out = rx.recv_timeout(Duration::from_secs(60)).expect("the host answers");
        lines.extend(out.lines.iter().map(|(_, l)| l.clone()));
    };
    step(None, &mut ask);
    let mount = content.mount_session(ClientMods::Presentation, Vec::new());
    step(Some((4, ClientScripts::Pending)), &mut ask);
    step(Some((4, ClientScripts::Allowed)), &mut ask);
    content.end_session(mount);
    let mount = content.mount_session(ClientMods::Any, Vec::new());
    ask(Job::Frame(Box::default(), None));
    ask(Job::Frame(Box::default(), None));
    content.end_session(mount);
    step(None, &mut ask);
    tx.send(Job::Shutdown).unwrap();
    done.recv_timeout(Duration::from_secs(10)).expect("the host goes away");
    let _ = std::fs::remove_dir_all(&dir);
    let of = |name: &str| -> Vec<&str> {
        let tag = format!("[{name}] light");
        lines
            .iter()
            .filter(|l| l.contains(&tag))
            .map(|l| l.rsplit_once(r"light\t").map_or("", |(_, r)| r.trim()))
            .collect()
    };
    assert_eq!(of("lamp"), ["function", "nil", "function"], "{lines:#?}");
    assert_eq!(of("plain"), ["nil"], "started once: {lines:#?}");
    let again: Vec<&String> = lines.iter().filter(|l| l.contains("lamp started again")).collect();
    assert_eq!(again.len(), 2, "{lines:#?}");
    assert!(again[0].contains("the session switches client mods' view changes off"), "{again:?}");
    assert!(again[1].contains("client mods' view changes are on again"), "{again:?}");
}
