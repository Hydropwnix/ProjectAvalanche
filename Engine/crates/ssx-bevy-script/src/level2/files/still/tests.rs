use std::path::PathBuf;

use ssx_content::movie::write::{
    BASE_SEQ, Seq, av1_private, cluster, ebml_header, file, info, simple_block, unit, video_track,
};

use super::*;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("ssx-still-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn movie(w: u64, h: u64, seq: Seq) -> Vec<u8> {
    let tracks = ssx_content::movie::write::element(0x1654_AE6B, &video_track(1, w, h, &av1_private(seq), None));
    let blocks = [simple_block(1, 0, 0x80, &unit()), simple_block(1, 34, 0, &unit())];
    file(&[info(1000.0), tracks, cluster(0, &blocks)])
}

fn folder(dir: &Dir, files: &[(&str, &[u8])]) -> UserFolder {
    let movies = dir.0.join("shop").join("movie");
    std::fs::create_dir_all(&movies).unwrap();
    for (name, bytes) in files {
        std::fs::write(movies.join(name), bytes).unwrap();
    }
    UserFolder::open(&dir.0, "shop").unwrap()
}

#[test]
fn a_still_is_refused_with_its_reason_before_decoding() {
    let dir = Dir::new("refused");
    let not_webm = ebml_header("matroska");
    let big_seq = Seq { w: 3840, h: 2160, ..BASE_SEQ };
    let (big, lying) = (movie(3840, 2160, big_seq), movie(640, 360, BASE_SEQ));
    let f = folder(&dir, &[("text.webm", b"\x1a\x45\xdf\xa3 not really a movie"), ("mkv.webm", &not_webm)]);
    let missing = first_picture(&f, "gone.webm").unwrap_err();
    assert!(missing.starts_with("gone.webm: "), "{missing}");
    for name in ["text.webm", "mkv.webm"] {
        let why = first_picture(&f, name).unwrap_err();
        assert!(why.starts_with(&format!("{name}: ")) && why.len() > name.len() + 2, "{why}");
    }
    let f = folder(&dir, &[("big.webm", &big), ("lying.webm", &lying)]);
    let why = first_picture(&f, "big.webm").unwrap_err();
    assert!(why.starts_with("big.webm: ") && why.contains("a width of 3840 pixels (from 16 to 1920)"), "{why}");
    let why = first_picture(&f, "lying.webm").unwrap_err();
    assert!(why.contains("the track is 640 × 360, its AV1 sequence header 320 × 180"), "{why}");
}
