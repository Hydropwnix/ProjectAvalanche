use serde_json::json;
use ssx_content::hash::{ContentHash, ContentIndex};

use super::*;
use crate::folder::tests::Temp;

const FILES: [&str; 3] =
    ["big/data0/data/a.bin", "big/cache1/data/xenon/attribdb/ge_attribdb.vlt", "disc/data/common/fmv/alps.vp6"];

fn rows(paths: &[&str]) -> String {
    let mut index = ContentIndex::default();
    for path in paths {
        index.entries.insert((*path).to_owned(), (path.len() as u64, ContentHash::of(path.as_bytes())));
    }
    index.to_tsv()
}

fn put(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn finished(name: &str) -> Temp {
    let temp = Temp::new(name);
    for path in FILES {
        put(&temp.0, path, path);
    }
    put(&temp.0, INDEX_FILE, &rows(&FILES));
    put(&temp.0, MARKER, &json!({ "format": 2, "complete": true }).to_string());
    put(&temp.0, SETUP_LOCK, "");
    temp
}

#[test]
fn the_lists_say_what_is_the_setups() {
    let temp = finished("owned");
    let owned = Owned::of(&temp.0).unwrap();
    assert_eq!(owned.files.len(), FILES.len());
    assert_eq!(owned.bytes(), FILES.iter().map(|path| path.len() as u64).sum::<u64>());
    assert!(owned.folders.contains(Path::new("big")) && owned.folders.contains(Path::new("disc/data/common/fmv")));
    assert_eq!(owned.records, [INDEX_FILE, MARKER, SETUP_LOCK]);
    assert!(owned.is_alone().unwrap());
    fs::remove_file(temp.0.join(FILES[0])).unwrap();
    put(&temp.0, "big/data0/data/mine.txt", "mine");
    let owned = Owned::of(&temp.0).unwrap();
    assert_eq!(owned.files.len(), FILES.len() - 1);
    assert!(!owned.files.contains_key(Path::new("big/data0/data/mine.txt")) && !owned.is_alone().unwrap());
}

#[test]
fn a_players_file_anywhere_is_seen() {
    let temp = finished("alone");
    for mine in ["mine.txt", "big/mine.txt", "disc/data/common/fmv/mine.vp6", "big/mine/empty"] {
        let path = temp.0.join(mine);
        if mine.ends_with("empty") {
            fs::create_dir_all(&path).unwrap()
        } else {
            fs::write(&path, "mine").unwrap()
        }
        assert!(!Owned::of(&temp.0).unwrap().is_alone().unwrap(), "{mine}");
        if path.is_dir() {
            fs::remove_dir_all(temp.0.join("big/mine")).unwrap()
        } else {
            fs::remove_file(path).unwrap()
        }
    }
    assert!(Owned::of(&temp.0).unwrap().is_alone().unwrap());
}

#[test]
fn a_setup_that_stopped_has_its_rows() {
    let temp = finished("stopped");
    fs::rename(temp.0.join(INDEX_FILE), temp.0.join(ROWS_FILE)).unwrap();
    put(&temp.0, MARKER, &json!({ "format": 2, "complete": false }).to_string());
    put(&temp.0, "big/data0/half.bin", "an archive that was being unpacked");
    let owned = Owned::of(&temp.0).unwrap();
    assert_eq!(owned.files.len(), FILES.len(), "the finished parts' files");
    assert!(!owned.is_alone().unwrap());
}

#[test]
fn without_the_marker_or_a_list_nothing_is() {
    let temp = finished("none");
    assert_eq!(Owned::of(&temp.0.join("nothing")), Err(NoList::Missing));
    assert_eq!(Owned::of(&temp.0.join(FILES[0])), Err(NoList::Missing), "a file");
    for bad in [rows(&FILES).replace("big/data0", "big/../../x"), "nonsense".into(), format!("{}x", rows(&FILES))] {
        put(&temp.0, INDEX_FILE, &bad);
        assert!(matches!(Owned::of(&temp.0), Err(NoList::Unreadable(_))), "{bad}");
    }
    fs::remove_file(temp.0.join(INDEX_FILE)).unwrap();
    assert!(matches!(Owned::of(&temp.0), Err(NoList::Unreadable(_))), "versions before 0.3.0");
    let marker = fs::read_to_string(temp.0.join(MARKER)).unwrap();
    let alone = Temp::new("marker-alone");
    put(&alone.0, MARKER, &marker);
    assert_eq!(Owned::of(&alone.0).unwrap().records, [MARKER], "what a cut deletion leaves");
    put(&alone.0, "big/data0/mine.txt", "the player's");
    assert!(matches!(Owned::of(&alone.0), Err(NoList::Unreadable(_))), "the setup's marker as it was");
    put(&alone.0, MARKER, &json!({ "format": 2, "complete": false, DELETING: true }).to_string());
    let left = Owned::of(&alone.0).unwrap();
    assert!(left.files.is_empty() && left.records == [MARKER], "{left:?}");
    put(&temp.0, INDEX_FILE, &rows(&FILES));
    for bad in ["", "{}", "[]", r#"{"format": "2"}"#] {
        put(&temp.0, MARKER, bad);
        assert_eq!(Owned::of(&temp.0), Err(NoList::NotOurs), "{bad:?}");
    }
    fs::remove_file(temp.0.join(MARKER)).unwrap();
    assert_eq!(Owned::of(&temp.0), Err(NoList::NotOurs), "a developer's extraction");
}

#[cfg(unix)]
#[test]
fn what_a_link_leads_to_is_nobodys_to_delete() {
    use std::os::unix::fs::symlink;
    let temp = finished("links");
    let outside = Temp::new("links-outside");
    put(&outside.0, "data/a.bin", "theirs");
    fs::remove_dir_all(temp.0.join("big/data0")).unwrap();
    symlink(&outside.0, temp.0.join("big/data0")).unwrap();
    fs::remove_file(temp.0.join(FILES[2])).unwrap();
    symlink(outside.0.join("data/a.bin"), temp.0.join(FILES[2])).unwrap();
    let owned = Owned::of(&temp.0).unwrap();
    assert_eq!(owned.files.keys().collect::<Vec<_>>(), [Path::new(FILES[1])]);
    assert!(!owned.folders.iter().any(|dir| dir.starts_with("big/data0")) && !owned.is_alone().unwrap());
    let by_link = outside.0.join("to the data");
    symlink(&temp.0, &by_link).unwrap();
    assert_eq!(Owned::of(&by_link).unwrap().folder, fs::canonicalize(&temp.0).unwrap());
}
