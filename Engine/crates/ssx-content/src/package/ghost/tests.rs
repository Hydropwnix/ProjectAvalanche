use ssx_formats::ghost::{RECORDER_BUILD, RECORDER_STREAMS, REPLAY_BUFFER_SIZE, UserHeader, compress};

use super::*;
use crate::check::{Severity, check_package};
use crate::test_dir::TestDir;

fn replay(score: u32) -> Vec<u8> {
    let header = UserHeader { gamertag: "Probe".into(), gear_flags: 0, score, build: RECORDER_BUILD };
    compress(&GhostFile::empty(header, &RECORDER_STREAMS).unwrap().write().unwrap()).unwrap()
}

#[test]
fn a_package_replay_is_read_under_the_buffers_cap_by_the_games_reader() {
    let d = TestDir::new("ghost-read");
    d.write_bytes("ghosts/ok.bin", &replay(41_250));
    let mut long = replay(1);
    long.resize(REPLAY_BUFFER_SIZE + 1, 0);
    d.write_bytes("ghosts/long.bin", &long);
    d.write_bytes("ghosts/bad.bin", b"\x00\x00\x00\x10GCMP not a zlib stream");
    d.write_bytes("ghosts/ok.ghst", &replay(1));
    let tree = PackageTree::open(&d.0).unwrap();
    assert_eq!(read_ghost(&tree, "ghosts/ok.bin").unwrap().header.score, 41_250);
    let e = read_ghost(&tree, "ghosts/long.bin").unwrap_err();
    assert!(e.contains(&format!("{}", REPLAY_BUFFER_SIZE)), "{e}");
    let e = read_ghost(&tree, "ghosts/bad.bin").unwrap_err();
    assert!(e.contains("not a ghost replay the game reads"), "{e}");
    let e = read_ghost(&tree, "ghosts/ok.ghst").unwrap_err();
    assert!(e.contains("a ghost is the game's replay file (.bin"), "{e}");
    assert!(read_ghost(&tree, "ghosts/none.bin").is_err());
}

#[test]
fn mod_check_reports_each_replay() {
    let d = TestDir::new("ghost-check");
    let head = "[resource]\nname = \"pack\"\nversion = \"1.0.0\"\napi = 1\n";
    let add = "[add]\n\"ghost/ok\" = \"ghosts/ok.bin\"\n\"ghost/bad\" = \"ghosts/bad.bin\"\n\"ghost/long\" = \"ghosts/long.bin\"\n";
    d.write("resource.toml", &format!("{head}{add}"));
    d.write_bytes("ghosts/ok.bin", &replay(7));
    d.write_bytes("ghosts/bad.bin", &replay(7)[..20]);
    d.write_bytes("ghosts/long.bin", &vec![0; REPLAY_BUFFER_SIZE + 1]);
    let c = check_package(&d.0, &crate::texture::Limits::default());
    let of = |s: Severity| -> Vec<String> {
        c.findings.iter().filter(|f| f.severity == s).map(|f| format!("{}:{}: {}", f.file, f.line, f.message)).collect()
    };
    let notes = of(Severity::Note);
    assert!(
        notes.iter().any(|n| n.starts_with("resource.toml:6: pack:ghost/ok: a ghost replay of \"Probe\", score 7")),
        "{notes:#?}"
    );
    let errors = of(Severity::Error);
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors.iter().any(|e| e.starts_with("resource.toml:7: pack:ghost/bad: ")), "{errors:#?}");
    assert!(errors.iter().any(|e| e.starts_with("resource.toml:8: pack:ghost/long: ")), "{errors:#?}");
}
