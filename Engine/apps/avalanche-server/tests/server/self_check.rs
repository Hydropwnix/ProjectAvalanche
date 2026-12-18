use std::process::{Command, Stdio};

use crate::common::temp_dir;

#[test]
fn the_self_check_answers_alone_in_an_empty_folder() {
    let dir = temp_dir("self-check");
    let (home, update) = (dir.join("home"), dir.join("update"));
    std::fs::create_dir_all(&home).expect("the home");
    std::fs::create_dir_all(&update).expect("the folder");
    let program = update.join(if cfg!(windows) { "avalanche-server.exe" } else { "avalanche-server" });
    std::fs::copy(env!("CARGO_BIN_EXE_avalanche-server"), &program).expect("the program copied");
    let start = |args: &[&str]| {
        let mut command = Command::new(&program);
        command.args(args).current_dir(&update).stdin(Stdio::null());
        command.env("HOME", &home).env("USERPROFILE", &home).output().expect("the program starts")
    };
    let out = start(&["--self-check"]);
    assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(start(&["--self-check", "check"]).status.code(), Some(2), "beside a command it is refused");
    std::fs::remove_file(&program).expect("removed");
    for folder in [&home, &update] {
        assert_eq!(std::fs::read_dir(folder).expect("read").count(), 0, "{}", folder.display());
    }
    std::fs::remove_dir_all(&dir).expect("removed");
}
