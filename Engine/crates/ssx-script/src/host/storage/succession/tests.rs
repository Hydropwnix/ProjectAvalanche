use std::path::PathBuf;
use std::time::Duration;

use super::*;
use crate::value::NetValue;

const CAPS: StorageCaps = StorageCaps { keys: 4, bytes: 4096, flush_every: Duration::from_secs(1) };

fn root(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ssx-script-succession-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn stored(root: &Path, package: &str, file: StoreFile, values: &[(&str, f64)]) {
    let mut st = Store::open_file(root, package, file, &CAPS);
    for (k, v) in values {
        st.set(k, Some(&NetValue::Number(*v)), &CAPS).unwrap();
    }
    let (dir, bytes) = st.snapshot().unwrap();
    write_file(&dir, file, &bytes).unwrap();
}

fn values(root: &Path, package: &str, file: StoreFile) -> Vec<(String, Option<NetValue>)> {
    let st = Store::open_file(root, package, file, &CAPS);
    st.key_names().map(|k| (k.to_string(), st.get(k))).collect()
}

fn olds(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn three_stores_are_merged_within_the_caps() {
    let r = root("merge");
    stored(&r, "merged", StoreFile::Storage, &[("own", 1.0)]);
    stored(&r, "a", StoreFile::Storage, &[("best_a", 2.0)]);
    stored(&r, "b", StoreFile::Storage, &[("best_b", 3.0), ("runs_b", 4.0)]);
    stored(&r, "c", StoreFile::Storage, &[("best_c", 5.0)]);
    let all = olds(&["a", "b", "c", "absent"]);
    let plan = plan(&r, StoreFile::Storage, "merged", &all, &CAPS).unwrap();
    assert_eq!(plan.moves.len(), 3, "four keys at most: own + three");
    assert_eq!(plan.left.len(), 1);
    assert_eq!((plan.left[0].0.as_str(), plan.left[0].1.as_str()), ("c", "best_c"));
    assert!(plan.left[0].2.contains("4 keys"), "{:?}", plan.left);
    assert_eq!(apply(&r, StoreFile::Storage, "merged", &all, &CAPS), Ok(3));
    let keys: Vec<String> = values(&r, "merged", StoreFile::Storage).into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, ["best_a", "best_b", "own", "runs_b"]);
    assert_eq!(values(&r, "merged", StoreFile::Storage)[0].1, Some(NetValue::Number(2.0)));
    assert!(values(&r, "a", StoreFile::Storage).is_empty() && values(&r, "b", StoreFile::Storage).is_empty());
    assert_eq!(values(&r, "c", StoreFile::Storage).len(), 1, "what did not fit stays with its package");
    assert!(!r.join("absent").exists(), "no folder is made for a package that has none");
    assert_eq!(apply(&r, StoreFile::Storage, "merged", &all, &CAPS), Ok(0), "nothing more fits");
}

#[test]
fn a_collision_refuses_the_whole_move() {
    let r = root("collide");
    stored(&r, "merged", StoreFile::Profile, &[("level", 1.0)]);
    stored(&r, "a", StoreFile::Profile, &[("coins", 2.0)]);
    stored(&r, "b", StoreFile::Profile, &[("level", 9.0)]);
    let both = olds(&["a", "b"]);
    let why = apply(&r, StoreFile::Profile, "merged", &both, &CAPS).unwrap_err();
    assert_eq!(why, "the stored value level of b and of merged would be one (profile.bin)");
    assert_eq!(values(&r, "a", StoreFile::Profile).len(), 1, "nothing moved");
    stored(&r, "b", StoreFile::Profile, &[("level", 1.0)]);
    assert_eq!(apply(&r, StoreFile::Profile, "merged", &both, &CAPS), Ok(2), "the same bytes: moved before");
    assert!(values(&r, "b", StoreFile::Profile).is_empty());
    std::fs::write(r.join("a/profile.bin"), b"AVPROF\x00\x01 cut short").unwrap();
    let why = apply(&r, StoreFile::Profile, "merged", &both, &CAPS).unwrap_err();
    assert!(why.starts_with("a: profile.bin does not read back"), "{why}");
}

fn files(root: &Path, packages: &[&str], file: StoreFile) -> Vec<Option<Vec<u8>>> {
    packages.iter().map(|p| std::fs::read(root.join(p).join(file.name())).ok()).collect()
}

#[test]
fn a_move_cut_after_any_write_is_finished_by_the_next() {
    let setup = |tag: &str| {
        let r = root(tag);
        stored(&r, "merged", StoreFile::Storage, &[("own", 1.0)]);
        stored(&r, "a", StoreFile::Storage, &[("best_a", 2.0)]);
        stored(&r, "b", StoreFile::Storage, &[("best_b", 3.0), ("runs_b", 4.0)]);
        stored(&r, "c", StoreFile::Storage, &[("best_c", 5.0)]);
        r
    };
    let all = olds(&["a", "b", "c"]);
    let names = ["merged", "a", "b", "c"];
    let whole = setup("cut-whole");
    assert_eq!(apply(&whole, StoreFile::Storage, "merged", &all, &CAPS), Ok(3));
    let end = files(&whole, &names, StoreFile::Storage);
    let count = setup("cut-count");
    let (_, ws) = writes(&count, StoreFile::Storage, "merged", &all, &CAPS).unwrap();
    let order: Vec<&str> = ws.iter().map(|w| w.package.as_str()).collect();
    assert_eq!(order, ["merged", "a", "b"], "the new file first; c keeps its value, its file is not written");
    for cut in 0..ws.len() {
        let r = setup(&format!("cut{cut}"));
        let (_, ws) = writes(&r, StoreFile::Storage, "merged", &all, &CAPS).unwrap();
        for w in &ws[..cut] {
            w.write().unwrap();
        }
        assert!(apply(&r, StoreFile::Storage, "merged", &all, &CAPS).is_ok(), "cut after {cut}: no refusal");
        assert_eq!(files(&r, &names, StoreFile::Storage), end, "cut after {cut} write(s)");
        assert_eq!(apply(&r, StoreFile::Storage, "merged", &all, &CAPS), Ok(0));
        let _ = std::fs::remove_dir_all(&r);
    }
    let keys: Vec<String> = values(&whole, "merged", StoreFile::Storage).into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, ["best_a", "best_b", "own", "runs_b"]);
    assert_eq!(values(&whole, "c", StoreFile::Storage).len(), 1);
    for r in [whole, count] {
        let _ = std::fs::remove_dir_all(&r);
    }
}
