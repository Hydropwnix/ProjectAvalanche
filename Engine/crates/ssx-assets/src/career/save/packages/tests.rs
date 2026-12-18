use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ssx-package-record-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn writes_are_recorded_by_package_name_within_the_caps() {
    let mut r = PackageRecord::default();
    r.add("cheat-menu").unwrap();
    r.add("cheat-menu").unwrap();
    r.add("shop.tweaks_2").unwrap();
    assert_eq!(r.writes, BTreeMap::from([("cheat-menu".into(), 2), ("shop.tweaks_2".into(), 1)]));
    for bad in ["", "Cheat", "a/b", "..", "with space", "\"quote", &"x".repeat(MAX_NAME + 1)] {
        assert_eq!(r.add(bad), Err(RecordError::Name(bad.to_string())), "{bad:?}");
    }
    let mut full = PackageRecord::default();
    for i in 0..MAX_PACKAGES {
        full.add(&format!("p{i}")).unwrap();
    }
    assert_eq!(full.can_add("one-more"), Err(RecordError::Full));
    assert_eq!(full.add("p0"), Ok(()), "a recorded package still counts");
    let mut top = PackageRecord { writes: BTreeMap::from([("x".into(), i64::MAX)]) };
    top.add("x").unwrap();
    assert_eq!(top.writes["x"], i64::MAX, "the count saturates");
}

#[test]
fn the_file_is_read_strictly() {
    let mut r = PackageRecord::default();
    r.add("cheat-menu").unwrap();
    assert_eq!(PackageRecord::parse(&r.write()), Ok(r.clone()), "what is written reads back");
    assert_eq!(PackageRecord::parse("format = 1\n"), Ok(PackageRecord::default()));
    let bad = [
        ("", "no format"),
        ("format = 2\n", "a later format"),
        ("format = \"1\"\n", "a format that is no integer"),
        ("format = 1\nextra = true\n", "an unknown key"),
        ("format = 1\nwrites = 3\n", "writes no table"),
        ("format = 1\n[writes]\n\"cheat-menu\" = 0\n", "a count of 0"),
        ("format = 1\n[writes]\n\"cheat-menu\" = -4\n", "a negative count"),
        ("format = 1\n[writes]\n\"cheat-menu\" = \"many\"\n", "a count that is no integer"),
        ("format = 1\n[writes]\n\"Cheat Menu\" = 1\n", "no package name"),
        ("format = 1\n[writes]\n\"../x\" = 1\n", "a path"),
        ("format = 1\n[writes\n", "no TOML"),
    ];
    for (text, why) in bad {
        assert!(PackageRecord::parse(text).is_err(), "{why}: {text:?}");
    }
    let huge = format!("format = 1\n# {}\n", "x".repeat(MAX_FILE_BYTES as usize));
    assert!(PackageRecord::parse(&huge).is_err(), "past the file's cap");
}

#[test]
fn the_record_beside_the_save_and_its_absence() {
    let dir = scratch("record");
    let save = dir.join("profile.sav");
    assert_eq!(PackageRecord::read_file(&save).unwrap(), None, "no record");
    PackageRecord::default().write_file(&save).unwrap();
    assert!(!record_path(&save).exists(), "an empty record writes no file");
    let mut r = PackageRecord::default();
    r.add("cheat-menu").unwrap();
    r.write_file(&save).unwrap();
    assert_eq!(record_path(&save), dir.join("profile.sav.packages.toml"));
    assert_eq!(PackageRecord::read_file(&save).unwrap(), Some(r));
    std::fs::write(record_path(&save), "x".repeat(MAX_FILE_BYTES as usize + 1)).unwrap();
    assert!(PackageRecord::read_file(&save).is_err(), "past the cap");
    std::fs::remove_file(record_path(&save)).unwrap();
    std::fs::create_dir(record_path(&save)).unwrap();
    assert!(PackageRecord::read_file(&save).is_err(), "no regular file");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_keep_aside_copies_the_save_as_it_is_on_the_disk() {
    let dir = scratch("keep");
    let save = dir.join("profile.sav");
    assert_eq!(keep_aside(&save).unwrap(), None, "a new profile has nothing to keep");
    std::fs::write(&save, b"before the package").unwrap();
    assert_eq!(keep_aside(&save).unwrap(), Some(dir.join("profile.sav.keep")));
    assert_eq!(std::fs::read(keep_path(&save)).unwrap(), b"before the package");
    std::fs::write(&save, b"a later run").unwrap();
    keep_aside(&save).unwrap();
    assert_eq!(std::fs::read(keep_path(&save)).unwrap(), b"a later run", "a later run's copy replaces it");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unread_record_is_moved_aside_never_written_over() {
    let dir = scratch("unread");
    let save = dir.join("profile.sav");
    std::fs::write(record_path(&save), "format = 1\nwrites = 3\n").unwrap();
    assert!(PackageRecord::read_file(&save).is_err());
    let mut r = PackageRecord::default();
    r.add("cheat-menu").unwrap();
    let aside = write_record(&save, &r, true).unwrap();
    assert_eq!(aside, Some(dir.join("profile.sav.packages.unread1")));
    assert_eq!(std::fs::read_to_string(dir.join("profile.sav.packages.unread1")).unwrap(), "format = 1\nwrites = 3\n");
    assert_eq!(PackageRecord::read_file(&save).unwrap(), Some(r.clone()));
    assert_eq!(write_record(&save, &r, false).unwrap(), None, "a read record is written over");
    std::fs::write(record_path(&save), "format = 9\n").unwrap();
    for unread in [true, false] {
        let e = format!("{:#}", write_record(&save, &r, unread).unwrap_err());
        assert!(e.contains("newer version"), "{e}");
    }
    assert_eq!(std::fs::read_to_string(record_path(&save)).unwrap(), "format = 9\n");
    std::fs::remove_dir_all(&dir).unwrap();
}
