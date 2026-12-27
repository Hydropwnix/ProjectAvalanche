use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use windows_sys::Win32::Security::{INHERIT_ONLY_ACE, WinWorldSid};
use windows_sys::Win32::Storage::FileSystem::{FILE_ALL_ACCESS, FILE_GENERIC_READ, READ_CONTROL};
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};

use super::Scratch;
use crate::sys::owner::{self, Dacl, Entry, Sid};
use crate::{Error, Options};

const ALLOW: u8 = ACCESS_ALLOWED_ACE_TYPE as u8;
const DENY: u8 = ACCESS_DENIED_ACE_TYPE as u8;

fn expected() -> Vec<Entry> {
    let full = |sid| Entry { kind: ALLOW, flags: 0, mask: FILE_ALL_ACCESS, sid: Some(sid) };
    owner::trustees().unwrap().into_iter().map(full).collect()
}

fn dacl_at(path: &Path) -> Dacl {
    let file = std::fs::OpenOptions::new().access_mode(READ_CONTROL).open(path).unwrap();
    owner::dacl(&file).unwrap()
}

fn assert_owner_only(dacl: &Dacl, what: &str) {
    assert!(dacl.protected, "{what}: protected, nothing inherited: {dacl:?}");
    assert_eq!(dacl.entries.as_deref(), Some(expected().as_slice()), "{what}: exactly the three entries");
}

#[test]
fn an_owner_only_file_has_its_dacl_from_the_creation_on() {
    let s = Scratch::new("owner-only");
    let session = s.join("session.json");
    let r: Result<(), Error> = crate::replace_with(&session, &Options::owner_only(), |f| {
        assert_eq!(f.metadata().unwrap().len(), 0, "nothing written yet");
        assert_owner_only(&owner::dacl(f).unwrap(), "the partial file before its first byte");
        f.write_all(b"token 1").map_err(|e| Error::new("session", e))
    });
    r.unwrap();
    assert_owner_only(&dacl_at(&session), "replaced");
    crate::replace(&session, b"token 2", &Options::owner_only()).unwrap();
    assert_owner_only(&dacl_at(&session), "replaced again");
    crate::update(&session, &Options::owner_only(), 1024, |old| Ok::<_, Error>([old.unwrap(), b"!".to_vec()].concat()))
        .unwrap();
    assert_owner_only(&dacl_at(&session), "updated");
    assert_eq!(std::fs::read(&session).unwrap(), b"token 2!");
    crate::create(&s.join("netcode.key"), b"k", &Options::owner_only()).unwrap();
    assert_owner_only(&dacl_at(&s.join("netcode.key")), "created");
    let journal = |f: &mut std::fs::File| f.write_all(b"state 1").map_err(|e| Error::new("journal", e));
    crate::create_with(&s.join("journal"), &Options::owner_only(), journal).unwrap();
    assert_owner_only(&dacl_at(&s.join("journal")), "created from a writer");
    assert_eq!(s.names(), ["journal", "netcode.key", "session.json"]);
}

#[test]
fn an_owner_only_file_is_never_widened() {
    let s = Scratch::new("owner-only-kept");
    let key = s.join("identity.key");
    crate::create(&key, b"k", &Options::owner_only()).unwrap();
    assert_eq!(crate::sys::mode_of(&key), Some(owner::MODE));
    crate::replace(&key, b"k2", &Options::new()).unwrap();
    assert_owner_only(&dacl_at(&key), "replaced by a wider write");
    crate::copy_new(&key, &s.join("copied.key")).unwrap();
    assert_owner_only(&dacl_at(&s.join("copied.key")), "copied");
    let settings = s.join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    assert_eq!(crate::sys::mode_of(&settings), None);
    crate::replace(&settings, b"{\"vsync\": true}", &Options::new()).unwrap();
    assert!(!dacl_at(&settings).protected, "the folder's inherited ACL");
    assert_eq!(crate::sys::mode_of(&settings), None);
}

#[test]
fn a_dacl_keeps_a_file_to_the_trustees_or_not() {
    let trustees = owner::trustees().unwrap();
    let everyone = Sid::well_known(WinWorldSid).unwrap();
    let entry = |kind, flags, mask, sid| Entry { kind, flags, mask, sid: Some(sid) };
    let kept = |protected, entries: Vec<Entry>| Dacl { protected, entries: Some(entries) }.keeps_to(&trustees);
    assert!(kept(true, expected()));
    assert!(kept(true, vec![entry(ALLOW, 0, FILE_ALL_ACCESS, trustees[2])]), "the user alone");
    assert!(!kept(false, expected()), "not protected: the folder can add entries");
    assert!(!Dacl { protected: true, entries: None }.keeps_to(&trustees), "no DACL: everyone");
    let with = |e: Entry| [expected(), vec![e]].concat();
    assert!(!kept(true, with(entry(ALLOW, 0, FILE_GENERIC_READ, everyone))), "everyone may read");
    assert!(kept(true, with(entry(DENY, 0, FILE_ALL_ACCESS, everyone))), "a deny entry");
    assert!(kept(true, with(entry(ALLOW, 0, 0, everyone))), "an entry without access");
    assert!(kept(true, with(entry(ALLOW, INHERIT_ONLY_ACE as u8, FILE_ALL_ACCESS, everyone))), "inherit-only");
    assert!(!kept(true, with(Entry { kind: 5, flags: 0, mask: FILE_ALL_ACCESS, sid: None })));
}

#[cfg(feature = "cap-std")]
#[test]
fn an_owner_only_file_in_a_folder_handle_has_its_dacl() {
    let s = Scratch::new("owner-only-cap");
    let dir = cap_std::fs::Dir::open_ambient_dir(&s.0, cap_std::ambient_authority()).unwrap();
    crate::replace_in(&dir, "storage.bin", b"one", &Options::owner_only()).unwrap();
    assert_owner_only(&dacl_at(&s.join("storage.bin")), "replaced in the folder");
    crate::replace_in(&dir, "storage.bin", b"two", &Options::new()).unwrap();
    assert_owner_only(&dacl_at(&s.join("storage.bin")), "replaced by a wider write in the folder");
    let write = |f: &mut std::fs::File| f.write_all(b"x").map_err(|e| Error::new("x", e));
    crate::create_in(&dir, "a.png", &Options::owner_only(), write).unwrap();
    assert_owner_only(&dacl_at(&s.join("a.png")), "created in the folder");
    let e = crate::create_in(&dir, "a.png", &Options::owner_only(), write).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{e}");
    for bad in ["", ".", "..", "a/b", "a\\b"] {
        let e = owner::create_in(&dir, std::ffi::OsStr::new(bad)).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{bad:?}");
    }
    assert_eq!(std::fs::read(s.join("storage.bin")).unwrap(), b"two");
    assert_eq!(s.names(), ["a.png", "storage.bin"]);
}
