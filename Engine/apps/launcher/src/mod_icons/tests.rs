use std::collections::BTreeSet;
use std::path::PathBuf;

use sha2::{Digest, Sha256};
use ssx_modindex::Media;

use super::*;

pub(crate) fn webp(w: u32, h: u32) -> Vec<u8> {
    use image::ImageEncoder as _;
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 0x40, 0x80, 0xff]).collect();
    let mut out = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut out)
        .write_image(&rgba, w, h, image::ExtendedColorType::Rgba8)
        .expect("encoded");
    out
}

pub(crate) fn media_of(bytes: &[u8], w: u32, h: u32) -> Media {
    Media { file: format!("{}.webp", mods_index::hex(&Sha256::digest(bytes))), width: w, height: h }
}

fn place(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("launcher-icons-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's folder");
    dir
}

#[test]
fn a_kept_icon_reads_back_and_a_damaged_one_is_missing() {
    let app = place("damaged");
    let bytes = webp(32, 24);
    let media = media_of(&bytes, 64, 48);
    store(&app, 7, &media, &bytes, &BTreeSet::from([7])).expect("kept");
    let (kept, note) = Kept::read(&app);
    assert_eq!((kept.get(7), note), (Some(&media), None));
    let picture = load(&app, &media).expect("read back");
    assert_eq!((picture.width, picture.height), (32, 24));
    let path = dir(&app).join(&media.file);
    let mut damaged = bytes.clone();
    damaged[bytes.len() / 2] ^= 0x55;
    std::fs::write(&path, &damaged).unwrap();
    assert!(load(&app, &media).is_err_and(|e| e.contains("not the ones its name says")));
    std::fs::write(&path, vec![0u8; MAX_MEDIA_BYTES as usize + 1]).unwrap();
    assert!(load(&app, &media).is_err_and(|e| e.contains("over")), "{:?}", load(&app, &media).err());
    std::fs::remove_file(&path).unwrap();
    assert!(load(&app, &media).is_err_and(|e| e == "not kept"));
    std::fs::write(dir(&app).join(MAP), b"format = 1\nicon = 3\n").unwrap();
    let (kept, note) = Kept::read(&app);
    assert_eq!(kept, Kept::default());
    assert!(note.is_some_and(|n| n.starts_with(MAP)));
    let _ = std::fs::remove_dir_all(&app);
}

#[test]
fn a_kept_icon_larger_than_its_entry_is_refused_before_it_decodes() {
    let app = place("larger");
    let bytes = webp(32, 24);
    let small = media_of(&bytes, 16, 16);
    store(&app, 7, &small, &bytes, &BTreeSet::from([7])).expect("kept: its bytes are the file named");
    assert!(load(&app, &small).is_err_and(|e| e.contains("32 x 24") && e.contains("at most 16 x 16")));
    let _ = std::fs::remove_dir_all(&app);
}

#[test]
fn the_map_is_read_strictly() {
    let good = format!("{}.webp", "a".repeat(64));
    let entry = |id: &str, file: &str, w: &str| {
        format!("[[icon]]\nrepo_id = {id}\nfile = \"{file}\"\nwidth = {w}\nheight = 64\n")
    };
    let ok = format!("format = 1\n{}", entry("5", &good, "64"));
    assert!(Kept::parse(ok.as_bytes()).is_ok_and(|k| k.get(5).is_some()));
    for (bad, why) in [
        (format!("format = 2\n{}", entry("5", &good, "64")), "format 2"),
        (format!("format = 1\n{}", entry("0", &good, "64")), "no repository id"),
        (format!("format = 1\n{}", entry("5", "../x.webp", "64")), "not a media name"),
        (format!("format = 1\n{}", entry("5", &good.to_uppercase(), "64")), "not a media name"),
        (format!("format = 1\n{}", entry("5", &good, "8")), "16 … 4 096"),
        (format!("format = 1\n{}", entry("5", &good, "-1")), ""),
        (format!("format = 1\n{}{}", entry("5", &good, "64"), entry("5", &good, "64")), "twice"),
        (format!("format = 1\nmore = 1\n{}", entry("5", &good, "64")), "unknown field"),
    ] {
        let got = Kept::parse(bad.as_bytes());
        assert!(got.as_ref().is_err_and(|e| e.contains(why)), "{bad}: {got:?}");
    }
    let many: String = (1..=MAX_ICONS + 1).map(|i| entry(&i.to_string(), &good, "64")).collect();
    assert!(Kept::parse(format!("format = 1\n{many}").as_bytes()).is_err());
    assert!(Kept::parse(&vec![b' '; MAX_MAP_BYTES as usize + 1]).is_err_and(|e| e.contains("over")));
}

#[test]
fn a_file_no_project_names_is_deleted_and_nothing_else_is() {
    let app = place("prune");
    let (a, b) = (webp(16, 16), webp(20, 20));
    let (ma, mb) = (media_of(&a, 16, 16), media_of(&b, 20, 20));
    store(&app, 1, &ma, &a, &BTreeSet::from([1])).unwrap();
    std::fs::write(dir(&app).join("notes.txt"), b"the player's").unwrap();
    store(&app, 2, &mb, &b, &BTreeSet::from([2])).unwrap();
    let (kept, _) = Kept::read(&app);
    assert_eq!((kept.get(1), kept.get(2)), (None, Some(&mb)));
    assert!(!dir(&app).join(&ma.file).exists(), "the icon no project names is deleted");
    assert!(dir(&app).join(&mb.file).exists() && dir(&app).join("notes.txt").exists());
    assert!(store(&app, 3, &ma, &b, &BTreeSet::from([3])).is_err_and(|e| e.contains("its name says")));
    let _ = std::fs::remove_dir_all(&app);
}
