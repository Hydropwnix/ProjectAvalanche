use std::time::Duration;

use super::super::migrate::STAGING;
use super::super::{IN_USE_FILE, LIST_FILE, MAX_PROFILES, ProfileError, Store};
use super::Scratch;

fn old_install(s: &Scratch, name: Option<&str>) -> Vec<(&'static str, Vec<u8>)> {
    let files: Vec<(&'static str, Vec<u8>)> = vec![
        ("ssxvprofile", (0..=255u8).cycle().take(0x5781C).collect()),
        ("ssxvprofile.mods.toml", b"format = 1\n".to_vec()),
        ("ssxvghosts", vec![0x47; 4096]),
    ];
    std::fs::create_dir_all(s.join("Saves")).unwrap();
    for (n, b) in &files {
        std::fs::write(s.join("Saves").join(n), b).unwrap();
    }
    std::fs::write(s.join("Saves/ssxvprofile.partial"), b"half").unwrap();
    if let Some(name) = name {
        std::fs::write(s.join("settings.json"), format!(r#"{{"vsync": false, "player_name": "{name}"}}"#)).unwrap();
    }
    files
}

fn store(s: &Scratch) -> Store {
    Store::new(s.path()).with_wait(Duration::from_millis(200))
}

#[test]
fn the_first_open_copies_saves_into_the_first_profile() {
    let s = Scratch::new("migrate");
    let files = old_install(&s, Some("Liam"));
    let opened = store(&s).open().unwrap();
    let m = opened.migrated.expect("migrated");
    assert_eq!(m.name.as_deref(), Some("Liam"));
    assert_eq!(m.copied, ["ssxvprofile", "ssxvprofile.mods.toml", "ssxvghosts"]);
    assert_eq!(opened.list.profiles.len(), 1);
    assert_eq!(opened.list.active, m.id);
    let dir = store(&s).profile_dir(&m.id);
    for (n, b) in &files {
        assert_eq!(&std::fs::read(dir.join(n)).unwrap(), b, "{n} copied byte for byte");
        assert_eq!(&std::fs::read(s.join("Saves").join(n)).unwrap(), b, "{n} left in Saves/ for older builds");
    }
    assert_eq!(s.names(&format!("Profiles/{}", m.id)), ["ssxvghosts", "ssxvprofile", "ssxvprofile.mods.toml"]);
    assert!(!s.join(STAGING).exists());
    assert!(std::fs::read_to_string(s.join("settings.json")).unwrap().contains("\"player_name\": \"Liam\""));
    let again = store(&s).open().unwrap();
    assert!(again.migrated.is_none());
    assert_eq!(again.list, opened.list);
    assert_eq!(s.names("Profiles").len(), 2, "the list and one profile folder");
}

#[test]
fn a_fresh_install_gets_one_unnamed_profile() {
    let s = Scratch::new("fresh");
    let opened = store(&s).open().unwrap();
    let m = opened.migrated.unwrap();
    assert!(m.copied.is_empty() && m.name.is_none() && m.name_note.is_none());
    assert_eq!(opened.list.profiles[0].name, None);
    assert_eq!(s.names("Profiles"), [LIST_FILE]);
}

#[test]
fn a_name_the_rule_refuses_is_not_taken() {
    for bad in ["  Liam", "", "Li\\u0007am"] {
        let s = Scratch::new("badname");
        old_install(&s, Some(bad));
        let m = store(&s).open().unwrap().migrated.unwrap();
        assert!(m.name.is_none() && m.name_note.is_some(), "{bad:?}: {m:?}");
        assert_eq!(m.copied.len(), 3, "the progress comes along all the same");
    }
    let s = Scratch::new("brokensettings");
    old_install(&s, None);
    std::fs::write(s.join("settings.json"), b"{ broken").unwrap();
    let m = store(&s).open().unwrap().migrated.unwrap();
    assert!(m.name_note.unwrap().contains("cannot be read"));
}

#[cfg(unix)]
#[test]
fn a_link_in_saves_stops_the_migration_and_changes_nothing() {
    let s = Scratch::new("link");
    old_install(&s, Some("Liam"));
    std::fs::write(s.join("elsewhere"), b"not a save").unwrap();
    std::fs::remove_file(s.join("Saves/ssxvghosts")).unwrap();
    std::os::unix::fs::symlink(s.join("elsewhere"), s.join("Saves/ssxvghosts")).unwrap();
    let e = store(&s).open().unwrap_err();
    assert!(matches!(e, ProfileError::Foreign(..)), "{e}");
    assert!(!s.join("Profiles").exists() && !s.join(STAGING).exists());
    let s = Scratch::new("linkdir");
    std::fs::create_dir_all(s.join("real")).unwrap();
    std::os::unix::fs::symlink(s.join("real"), s.join("Saves")).unwrap();
    assert!(matches!(store(&s).open(), Err(ProfileError::Foreign(..))));
}

#[test]
fn an_interrupted_migration_is_made_again_from_the_start() {
    for step in 0..3 {
        let s = Scratch::new("interrupt");
        let files = old_install(&s, Some("Elise"));
        let staging = s.join(STAGING);
        if step >= 1 {
            std::fs::create_dir_all(staging.join("0123456789abcdef")).unwrap();
            std::fs::write(staging.join("0123456789abcdef/ssxvprofile"), b"half a copy").unwrap();
        }
        if step >= 2 {
            std::fs::write(staging.join(LIST_FILE), b"format = 1\n").unwrap();
        }
        let opened = store(&s).open().unwrap();
        let m = opened.migrated.unwrap();
        assert_ne!(m.id.as_str(), "0123456789abcdef", "step {step}: the leftover is not taken");
        assert!(!staging.exists(), "step {step}: the leftover is gone");
        let dir = store(&s).profile_dir(&m.id);
        for (n, b) in &files {
            assert_eq!(&std::fs::read(dir.join(n)).unwrap(), b, "step {step}: {n}");
        }
        assert_eq!(s.names("Profiles").len(), 2, "step {step}");
    }
}

#[cfg(unix)]
#[test]
fn a_copy_that_fails_leaves_no_profiles_and_no_leftover() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("copyfail");
    old_install(&s, Some("Liam"));
    let ghosts = s.join("Saves/ssxvghosts");
    std::fs::set_permissions(&ghosts, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&ghosts).is_ok() {
        return;
    }
    assert!(matches!(store(&s).open(), Err(ProfileError::Io(_))));
    assert!(!s.join("Profiles").exists() && !s.join(STAGING).exists());
    std::fs::set_permissions(&ghosts, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(store(&s).open().unwrap().migrated.unwrap().copied.len(), 3, "the next start migrates");
}

#[test]
fn profiles_are_created_renamed_picked_and_named_by_the_rule() {
    let s = Scratch::new("ops");
    old_install(&s, Some("Liam"));
    let st = store(&s);
    let first = st.open().unwrap().list.active;
    let (list, elise) = st.create("  Elise  ").unwrap();
    assert_eq!(list.get(&elise).unwrap().name.as_deref(), Some("Elise"));
    assert_eq!(list.active, elise, "a new profile is the one Play starts");
    assert!(!st.profile_dir(&elise).exists(), "no folder before it is played");
    assert!(matches!(st.create("liam"), Err(ProfileError::NameTaken(n)) if n == "Liam"));
    assert!(matches!(st.create("Li\u{202E}am"), Err(ProfileError::Name(_))));
    assert!(matches!(st.create(""), Err(ProfileError::Name(_))));
    assert!(matches!(st.rename(&elise, "LIAM"), Err(ProfileError::NameTaken(n)) if n == "Liam"));
    let list = st.rename(&elise, "elise").unwrap();
    assert_eq!(list.get(&elise).unwrap().name.as_deref(), Some("elise"), "its own name in another case");
    assert_eq!(st.set_active(&first).unwrap().active, first);
    assert!(matches!(st.set_active(&super::id('c')), Err(ProfileError::NotFound(_))));
    assert_eq!(st.read().unwrap().unwrap().active, first, "the file holds it");
    for i in 2..MAX_PROFILES {
        st.create(&format!("P{i}")).unwrap();
    }
    assert!(matches!(st.create("one more"), Err(ProfileError::Full)));
}

#[test]
fn a_profile_a_game_plays_is_neither_renamed_nor_deleted_nor_played_twice() {
    let s = Scratch::new("lease");
    let st = store(&s);
    let liam = st.open().unwrap().list.active;
    let (_, elise) = st.create("Elise").unwrap();
    let (lease, migrated) = st.lease(Some(&liam)).unwrap();
    assert!(migrated.is_none());
    assert!(s.join(&format!("Profiles/{liam}/{IN_USE_FILE}")).is_file());
    assert!(st.in_use(&liam).unwrap() && !st.in_use(&elise).unwrap());
    assert_eq!(st.read_playing().unwrap().1, std::slice::from_ref(&liam), "the list's look finds the played one alone");
    assert!(matches!(st.lease(Some(&liam)), Err(ProfileError::InUse(_))));
    assert!(matches!(st.rename(&liam, "Other"), Err(ProfileError::InUse(_))));
    let removed = std::cell::Cell::new(false);
    let e = st.delete(&liam, |_| {
        removed.set(true);
        Ok(())
    });
    assert!(matches!(e, Err(ProfileError::InUse(_))) && !removed.get());
    let (other, _) = st.lease(Some(&elise)).unwrap();
    assert_ne!(lease.save, other.save);
    assert_ne!(lease.save.parent(), other.save.parent(), "two folders: saves, ghosts and records apart");
    assert_eq!(lease.save, st.save_path(&liam));
    drop(lease);
    assert!(!st.in_use(&liam).unwrap(), "the lock goes with the lease");
    assert_eq!(st.rename(&liam, "Liam").unwrap().get(&liam).unwrap().name.as_deref(), Some("Liam"));
}

#[test]
fn a_lease_renames_its_own_profile_and_the_active_one_is_leased_by_default() {
    let s = Scratch::new("leasename");
    old_install(&s, None);
    let st = store(&s);
    let (mut lease, migrated) = st.lease(None).unwrap();
    assert!(migrated.is_some(), "a game started first migrates too");
    assert_eq!(lease.name, None);
    assert_eq!(lease.rename(" Zoe  Payne ").unwrap(), "Zoe Payne");
    assert_eq!(st.read().unwrap().unwrap().active_entry().unwrap().name.as_deref(), Some("Zoe Payne"));
    assert!(std::fs::read(&lease.save).is_ok(), "the copied save is the lease's");
    let (_, other) = st.create("Mac").unwrap();
    assert!(matches!(lease.rename("mac"), Err(ProfileError::NameTaken(n)) if n == "Mac"));
    let _ = other;
}

#[test]
fn delete_takes_the_folder_and_the_entry_and_moves_the_active_one() {
    let s = Scratch::new("delete");
    old_install(&s, Some("Liam"));
    let st = store(&s);
    let liam = st.open().unwrap().list.active;
    assert!(matches!(st.delete(&liam, |_| Ok(())), Err(ProfileError::LastProfile)));
    let (_, elise) = st.create("Elise").unwrap();
    st.set_active(&liam).unwrap();
    let e = st.delete(&liam, |_| Err("the trash said no".into()));
    assert!(matches!(e, Err(ProfileError::Io(ref w)) if w.contains("trash")), "{e:?}");
    assert!(st.profile_dir(&liam).join("ssxvprofile").is_file() && st.read().unwrap().unwrap().get(&liam).is_some());
    let mut handed = None;
    let list = st
        .delete(&liam, |dir| {
            handed = Some(dir.to_path_buf());
            std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(handed, Some(st.profile_dir(&liam)), "only the profile's own folder");
    assert!(list.get(&liam).is_none() && list.active == elise);
    assert!(!st.profile_dir(&liam).exists());
    assert!(s.join("Saves/ssxvprofile").is_file(), "Saves/ is not the profile's");
    let (_, mac) = st.create("Mac").unwrap();
    let list = st.delete(&mac, |_| panic!("no folder to remove")).unwrap();
    assert!(list.get(&mac).is_none());
}

#[test]
fn a_held_store_lock_is_waited_for_then_refused() {
    let s = Scratch::new("busy");
    let st = store(&s);
    st.open().unwrap();
    let held = st.lock().unwrap();
    assert!(matches!(st.create("Elise"), Err(ProfileError::Busy)));
    let freed = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(held);
    });
    assert!(st.create("Elise").is_ok(), "the wait outlasts a short hold");
    freed.join().unwrap();
}

#[test]
fn an_unreadable_list_is_never_written_over_and_repair_keeps_it_and_the_folders() {
    let s = Scratch::new("repair");
    old_install(&s, Some("Liam"));
    let st = store(&s);
    let liam = st.open().unwrap().list.active;
    let (_, elise) = st.create("Elise").unwrap();
    st.lease(Some(&elise)).map(drop).unwrap();
    std::fs::write(st.list_path(), b"format = 1\nactive = [").unwrap();
    for e in [st.open().unwrap_err(), st.create("Mac").unwrap_err(), st.lease(None).unwrap_err()] {
        assert!(matches!(e, ProfileError::List(ref w) if w.starts_with(LIST_FILE)), "{e:?}");
    }
    assert_eq!(std::fs::read(st.list_path()).unwrap(), b"format = 1\nactive = [", "not written over");
    std::fs::create_dir_all(s.join("Profiles/notes")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(s.join("Saves"), s.join("Profiles/cccccccccccccccc")).unwrap();
    let r = st.repair().unwrap();
    assert_eq!(std::fs::read(r.kept.unwrap()).unwrap(), b"format = 1\nactive = [");
    let mut ids: Vec<_> = r.list.profiles.iter().map(|e| e.id.clone()).collect();
    ids.sort();
    let mut want = vec![liam.clone(), elise.clone()];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(r.adopted, 2);
    assert!(r.list.profiles.iter().all(|e| e.name.is_none()), "the names were the old list's");
    assert!(st.save_path(&liam).is_file(), "the progress is where it was");
    assert_eq!(st.read().unwrap().unwrap(), r.list);
    let again = st.repair().unwrap();
    assert!(again.kept.is_none() && again.list == r.list);
}

#[test]
fn a_profiles_folder_without_any_profile_is_repaired_from_saves() {
    let s = Scratch::new("repairempty");
    let files = old_install(&s, Some("Liam"));
    std::fs::create_dir_all(s.join("Profiles")).unwrap();
    let st = store(&s);
    assert!(matches!(st.open(), Err(ProfileError::NoList)));
    let r = st.repair().unwrap();
    let m = r.migrated.unwrap();
    assert!(r.kept.is_none() && r.adopted == 0);
    assert_eq!(std::fs::read(st.save_path(&m.id)).unwrap(), files[0].1);
    assert_eq!(st.open().unwrap().list.active_entry().unwrap().name.as_deref(), Some("Liam"));
    assert!(!s.join(STAGING).exists());
}

#[cfg(unix)]
#[test]
fn a_linked_list_or_profiles_folder_is_refused() {
    let s = Scratch::new("linked");
    let st = store(&s);
    st.open().unwrap();
    let real = s.join("real.toml");
    std::fs::rename(st.list_path(), &real).unwrap();
    std::os::unix::fs::symlink(&real, st.list_path()).unwrap();
    assert!(matches!(st.read(), Err(ProfileError::List(ref w)) if w.contains("not a plain file")));
    let s = Scratch::new("linkeddir");
    std::fs::create_dir_all(s.join("real")).unwrap();
    std::os::unix::fs::symlink(s.join("real"), s.join("Profiles")).unwrap();
    assert!(matches!(store(&s).read(), Err(ProfileError::Foreign(..))));
    assert!(matches!(store(&s).open(), Err(ProfileError::Foreign(..))));
}

#[test]
fn a_list_that_would_not_read_back_as_written_is_left_as_it_was() {
    let s = Scratch::new("grows");
    let st = store(&s);
    let first = st.open().unwrap().list.active;
    let (_, elise) = st.create("Elise").unwrap();
    let mut text = std::fs::read_to_string(st.list_path()).unwrap();
    let extra: String = (0..3000).map(|k| format!("p{k:04}.q.r.s = 1\n")).collect();
    text = text.replacen(&format!("id = \"{elise}\"\n"), &format!("id = \"{elise}\"\n{extra}"), 1);
    std::fs::write(st.list_path(), &text).unwrap();
    assert!(text.len() < super::super::MAX_LIST_BYTES as usize, "premise: it reads ({} bytes)", text.len());
    assert!(st.read().unwrap().is_some());
    let refused =
        [st.set_active(&first).unwrap_err(), st.rename(&first, "Mac").unwrap_err(), st.create("Zed").unwrap_err()];
    for e in refused {
        assert!(matches!(e, ProfileError::Unwritable(ref w) if w.contains("larger than")), "{e:?}");
        assert!(e.to_string().starts_with("the profiles list would not read back as written"), "{e}");
    }
    assert_eq!(std::fs::read_to_string(st.list_path()).unwrap(), text, "not written");
    let (mut lease, _) = st.lease(None).unwrap();
    assert_eq!(lease.id, elise, "the game plays from it");
    assert!(matches!(lease.rename("Zed"), Err(ProfileError::Unwritable(_))));
}

#[test]
fn a_refusal_names_the_whole_path() {
    let deep: std::path::PathBuf =
        ["/home", &"d".repeat(90), "Project Avalanche", "Saves", "ssxvprofile"].iter().collect();
    let foreign = ProfileError::Foreign(deep.clone(), "a plain file").to_string();
    assert!(foreign.starts_with(&format!("{} is not a plain file", deep.display())), "{foreign}");
    let io = super::super::store::io(&deep, &std::io::Error::from(std::io::ErrorKind::PermissionDenied)).to_string();
    assert!(io.starts_with(&format!("{}: ", deep.display())), "{io}");
}
