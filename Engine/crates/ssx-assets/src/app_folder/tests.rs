use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ssx-app-folder-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("program")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        Scratch(dir)
    }

    fn join(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }

    fn program(&self) -> PathBuf {
        self.join("program")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(
    vars: &[(&str, OsString)],
    program: Result<PathBuf, String>,
    system: System,
) -> Result<AppFolder, AppFolderError> {
    let map: HashMap<String, OsString> = vars.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let env = move |k: &str| map.get(k).cloned();
    resolve(&Inputs { env: &env, program_dir: program, system })
}

fn os(p: &Path) -> OsString {
    p.as_os_str().to_owned()
}

#[test]
fn the_first_source_there_is_taken_and_the_others_noted() {
    let s = Scratch::new("order");
    let (home, rl) = (s.join("home"), s.join("rl"));
    std::fs::create_dir_all(&rl).unwrap();
    std::fs::create_dir_all(s.program().join(RECOMPLAUNCHER_FOLDER)).unwrap();
    std::fs::write(s.program().join(PORTABLE_MARKER), b"").unwrap();
    let all = [
        (HOME_ENV, os(&home)),
        (RECOMPLAUNCHER_DATA_ENV, os(&rl)),
        (RECOMPLAUNCHER_ENV, "1".into()),
        ("HOME", os(&home)),
    ];
    let f = run(&all, Ok(s.program()), System::Unix).unwrap();
    assert_eq!((f.path.as_path(), f.source), (home.as_path(), Source::Home));
    assert!(f.recomplauncher, "installed by RecompLauncher whatever names the folder");
    assert_eq!(f.ignored.len(), 2, "{:?}", f.ignored);
    let f = run(&all[1..], Ok(s.program()), System::Unix).unwrap();
    assert_eq!((f.path.as_path(), f.source), (rl.as_path(), Source::RecompLauncherEnv));
    assert!(f.ignored.iter().any(|n| n.contains(PORTABLE_MARKER)), "{:?}", f.ignored);
    let f = run(&all[3..], Ok(s.program()), System::Unix).unwrap();
    assert_eq!((f.path, f.source), (s.program().join(RECOMPLAUNCHER_FOLDER), Source::RecompLauncherFolder));
    assert!(f.recomplauncher, "recompdata beside the program");
    std::fs::remove_dir(s.program().join(RECOMPLAUNCHER_FOLDER)).unwrap();
    let f = run(&all[3..], Ok(s.program()), System::Unix).unwrap();
    assert_eq!((f.path, f.source), (s.program().join(PORTABLE_FOLDER), Source::Portable));
    assert!(!f.recomplauncher && f.ignored.is_empty());
    std::fs::remove_file(s.program().join(PORTABLE_MARKER)).unwrap();
    let f = run(&all[3..], Ok(s.program()), System::Unix).unwrap();
    assert_eq!((f.path, f.source), (home.join(".local/share/project-avalanche"), Source::System));
}

#[test]
fn an_empty_value_is_unset() {
    let s = Scratch::new("empty");
    let vars = [(HOME_ENV, OsString::new()), (RECOMPLAUNCHER_DATA_ENV, OsString::new()), ("HOME", os(&s.join("home")))];
    let f = run(&vars, Ok(s.program()), System::Unix).unwrap();
    assert_eq!(f.source, Source::System);
}

#[test]
fn a_named_folder_that_cannot_be_used_is_an_error_never_the_next_source() {
    let s = Scratch::new("hostile");
    std::fs::write(s.join("file"), b"x").unwrap();
    let home = ("HOME", os(&s.join("home")));
    for (key, source) in [(HOME_ENV, Source::Home), (RECOMPLAUNCHER_DATA_ENV, Source::RecompLauncherEnv)] {
        let e = run(&[(key, "relative/dir".into()), home.clone()], Ok(s.program()), System::Unix).unwrap_err();
        assert_eq!((e.source, &e.problem), (source, &Problem::Relative("relative/dir".into())));
        let e = run(&[(key, os(&s.join("file"))), home.clone()], Ok(s.program()), System::Unix).unwrap_err();
        assert_eq!((e.source, &e.problem), (source, &Problem::NotAFolder), "{e}");
        assert!(e.to_string().contains("is not a folder"), "{e}");
    }
    let gone = s.join("gone");
    let e = run(&[(RECOMPLAUNCHER_DATA_ENV, os(&gone)), home.clone()], Ok(s.program()), System::Unix).unwrap_err();
    assert_eq!((e.problem, e.path), (Problem::Missing, Some(gone.clone())));
    let f = run(&[(HOME_ENV, os(&gone)), home], Ok(s.program()), System::Unix).unwrap();
    assert_eq!(f.path, gone);
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_utf8_is_an_error() {
    use std::os::unix::ffi::OsStringExt;
    let raw = OsString::from_vec(b"/tmp/ssx-\xff-app".to_vec());
    let e = run(&[(HOME_ENV, raw.clone())], Err("none".into()), System::Unix).unwrap_err();
    assert!(matches!(e.problem, Problem::NotUnicode(_)), "{e}");
    assert_eq!(e.path, Some(PathBuf::from(raw)));
}

#[test]
fn a_marker_that_is_not_a_file_is_an_error() {
    let s = Scratch::new("marker");
    std::fs::create_dir(s.program().join(PORTABLE_MARKER)).unwrap();
    let home = [("HOME", os(&s.join("home")))];
    let e = run(&home, Ok(s.program()), System::Unix).unwrap_err();
    assert_eq!((e.source, e.problem), (Source::Portable, Problem::MarkerNotAFile));
    std::fs::remove_dir(s.program().join(PORTABLE_MARKER)).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(s.join("nothing"), s.program().join(PORTABLE_MARKER)).unwrap();
        let e = run(&home, Ok(s.program()), System::Unix).unwrap_err();
        assert_eq!(e.problem, Problem::MarkerNotAFile, "a dangling link");
        std::fs::remove_file(s.program().join(PORTABLE_MARKER)).unwrap();
    }
    std::fs::write(s.program().join(PORTABLE_MARKER), b"").unwrap();
    std::fs::write(s.program().join(PORTABLE_FOLDER), b"").unwrap();
    let e = run(&home, Ok(s.program()), System::Unix).unwrap_err();
    assert_eq!((e.source, e.problem), (Source::Portable, Problem::NotAFolder));
    std::fs::write(s.program().join(RECOMPLAUNCHER_FOLDER), b"").unwrap();
    let e = run(&home, Ok(s.program()), System::Unix).unwrap_err();
    assert_eq!((e.source, e.problem), (Source::RecompLauncherFolder, Problem::NotAFolder));
}

#[test]
fn without_the_programs_folder_only_the_environment_names_one() {
    let s = Scratch::new("noexe");
    let home = s.join("home");
    let f = run(&[(HOME_ENV, os(&home))], Err("gone".into()), System::Unix).unwrap();
    assert_eq!((f.source, f.program_dir), (Source::Home, None));
    let e = run(&[("HOME", os(&home))], Err("gone".into()), System::Unix).unwrap_err();
    assert_eq!(e.problem, Problem::NoProgramFolder("gone".into()));
}

#[test]
fn the_systems_folders() {
    let s = Scratch::new("system");
    let (h, p) = (s.join("home"), Ok(s.program()));
    let xdg = s.join("xdg");
    let f = run(&[("XDG_DATA_HOME", os(&xdg)), ("HOME", os(&h))], p.clone(), System::Unix).unwrap();
    assert_eq!(f.path, xdg.join("project-avalanche"));
    let f = run(&[("XDG_DATA_HOME", "rel".into()), ("HOME", os(&h))], p.clone(), System::Unix).unwrap();
    assert_eq!(f.path, h.join(".local/share/project-avalanche"), "a relative XDG_DATA_HOME is ignored");
    let e = run(&[("HOME", "rel".into())], p.clone(), System::Unix).unwrap_err();
    assert_eq!((e.source, e.problem), (Source::System, Problem::Relative("rel".into())));
    let e = run(&[], p.clone(), System::Unix).unwrap_err();
    assert!(matches!(e.problem, Problem::NoSystemFolder(_)), "{e}");
    let f = run(&[("HOME", os(&h))], p.clone(), System::MacOs).unwrap();
    assert_eq!(f.path, h.join("Library/Application Support/Project Avalanche"));
    let f = run(&[("LOCALAPPDATA", os(&xdg)), ("USERPROFILE", os(&h))], p.clone(), System::Windows).unwrap();
    assert_eq!(f.path, xdg.join("Project Avalanche"));
    let f = run(&[("USERPROFILE", os(&h))], p.clone(), System::Windows).unwrap();
    assert_eq!(f.path, h.join("AppData").join("Local").join("Project Avalanche"));
    let e = run(&[("LOCALAPPDATA", "rel".into()), ("USERPROFILE", os(&h))], p, System::Windows).unwrap_err();
    assert_eq!(e.problem, Problem::Relative("rel".into()), "never the next variable");
}

#[test]
fn the_write_check_makes_the_folder_and_says_when_it_cannot_write() {
    let s = Scratch::new("write");
    let folder = |path: PathBuf| AppFolder {
        path,
        source: Source::Portable,
        program_dir: None,
        recomplauncher: false,
        ignored: Vec::new(),
        dev_copy_of: None,
    };
    let ok = folder(s.join("program").join(PORTABLE_FOLDER));
    ensure_writable(&ok).unwrap();
    assert!(ok.path.is_dir());
    assert_eq!(std::fs::read_dir(&ok.path).unwrap().count(), 0, "the check's file is removed");
    std::fs::write(s.join("file"), b"x").unwrap();
    let e = ensure_writable(&folder(s.join("file").join("below"))).unwrap_err();
    assert!(matches!(e.problem, Problem::Unwritable(_)), "{e}");
    assert!(e.to_string().contains("not Program Files"), "{e}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro = s.join("read-only");
        std::fs::create_dir(&ro).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        let writable = std::fs::write(ro.join("probe"), b"").is_ok();
        let _ = std::fs::remove_file(ro.join("probe"));
        let result = ensure_writable(&folder(ro.clone()));
        assert_eq!(result.is_ok(), writable, "{result:?}");
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn every_error_names_what_to_do() {
    let problems = [
        Problem::Relative("x".into()),
        Problem::NotUnicode("x".into()),
        Problem::NotAFolder,
        Problem::Missing,
        Problem::NoProgramFolder("x".into()),
        Problem::NoSystemFolder("HOME is not set"),
        Problem::Unreadable("x".into()),
        Problem::Unwritable("x".into()),
    ];
    for source in
        [Source::Home, Source::RecompLauncherEnv, Source::RecompLauncherFolder, Source::Portable, Source::System]
    {
        for problem in &problems {
            let e = AppFolderError { source, path: Some(PathBuf::from("/x")), problem: problem.clone() };
            let text = e.to_string();
            assert!(text.ends_with('.') && text.len() > 40, "{text}");
        }
    }
    let marker = AppFolderError { source: Source::Portable, path: None, problem: Problem::MarkerNotAFile };
    assert!(marker.to_string().contains("portable.txt"));
}

#[test]
fn a_dev_build_is_a_published_one() {
    assert!(dev::is_dev("0.6.0-dev", Some(230)));
    for (version, number) in [("0.6.0-dev", None), ("0.6.0", Some(230)), ("0.6.0", None)] {
        assert!(!dev::is_dev(version, number), "{version} {number:?}: the folder of the others");
    }
}

#[test]
fn a_dev_build_uses_the_folder_in_the_folder() {
    let s = Scratch::new("dev");
    let home = [("HOME", os(&s.join("home")))];
    let normal = run(&home, Ok(s.program()), System::Unix).unwrap();
    let folder = dev::resolve(normal.clone()).unwrap();
    assert_eq!((&folder.path, &folder.dev_copy_of), (&normal.path.join("Dev"), &Some(normal.path.clone())));
    std::fs::create_dir_all(&folder.path).unwrap();
    std::fs::write(folder.path.join(dev::MARK), b"{}").unwrap();
    let handed = run(&[(HOME_ENV, os(&folder.path))], Ok(s.program()), System::Unix).unwrap();
    let handed = dev::resolve(handed).unwrap();
    assert_eq!((&handed.path, &handed.dev_copy_of), (&folder.path, &None));
    let managed = AppFolder { recomplauncher: true, ..normal.clone() };
    assert_eq!(dev::resolve(managed.clone()).unwrap(), managed);
    std::fs::remove_dir_all(&folder.path).unwrap();
    std::fs::write(&folder.path, b"").unwrap();
    assert_eq!(dev::resolve(normal).unwrap_err().problem, Problem::NotAFolder);
}
