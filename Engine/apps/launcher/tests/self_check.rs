use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("launcher-self-check-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::create_dir_all(dir.join("update")).unwrap();
        Folder(dir)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn files(&self) -> BTreeMap<PathBuf, Option<u64>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Option<u64>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = std::fs::symlink_metadata(&path).unwrap();
                out.insert(path.clone(), meta.is_file().then_some(meta.len()));
                if meta.is_dir() {
                    walk(&path, out);
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.0, &mut out);
        out
    }

    fn start(&self, args: &[&str]) -> Output {
        let dir = self.0.join("update");
        let program = dir.join(if cfg!(windows) { "Project Avalanche.exe" } else { "project-avalanche" });
        std::fs::copy(env!("CARGO_BIN_EXE_project-avalanche"), &program).unwrap();
        let home = self.0.join("home");
        let mut command = Command::new(&program);
        for name in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME"] {
            command.env(name, &home);
        }
        command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").env_remove("PROJECT_AVALANCHE_HOME");
        let out = command.args(args).current_dir(&dir).output().unwrap();
        std::fs::remove_file(&program).unwrap();
        out
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_self_check_answers_before_anything_else() {
    let f = Folder::new("alone");
    let before = f.files();
    let out = f.start(&["--self-check"]);
    assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(f.files(), before);
    for name in [".update-backup/journal", ".update-backup/avalanche-game", "portable.txt"] {
        f.write(&format!("update/{name}"), "cut");
    }
    let before = f.files();
    let out = f.start(&["--self-check"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(f.files(), before);
}

#[test]
fn the_option_stands_alone() {
    let f = Folder::new("more");
    let before = f.files();
    for args in [&["--self-check", "--play"][..], &["--print", "--self-check"]] {
        let out = f.start(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert_eq!(f.files(), before, "{args:?}");
    }
}
