use std::path::PathBuf;

use ssx_content::manifest::Action;

use super::*;
use crate::host::storage::write_file;

fn action(id: &str, key: Option<&str>) -> Action {
    Action { id: id.into(), title: id.to_uppercase(), description: String::new(), key: key.map(str::to_string) }
}

fn shown(name: &str) -> (String, String) {
    (name.to_uppercase(), "1.0.0".into())
}

fn folder(test: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("ssx-script-actions-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn bound(id: &str) -> Slot {
    Slot::Bound(id.into())
}

#[test]
fn the_players_slots_are_kept() {
    let root = folder("keep");
    let book = SettingsBook::new();
    let actions = vec![action("horn", Some("m")), action("lights", None)];
    book.add_actions("car", actions.clone(), Some(&root), shown("car")).unwrap();
    let all = book.package_actions();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].title.as_str(), all[0].order), ("CAR", 1));
    assert_eq!(all[0].slots, vec![(Slot::Untouched, Slot::Untouched); 2]);
    let before = book.actions_serial();
    book.set_slot("car", "horn", false, bound("num_7")).unwrap();
    book.set_slot("car", "horn", true, bound("pad:ls")).unwrap();
    book.set_slot("car", "lights", false, Slot::Cleared).unwrap();
    assert!(book.actions_serial() > before);
    assert!(book.set_slot("car", "nope", false, bound("m")).unwrap_err().contains("no action of this id"));
    assert!(book.set_slot("bus", "horn", false, bound("m")).unwrap_err().contains("no actions"));
    assert!(book.set_slot("car", "horn", false, bound("Num 7")).unwrap_err().contains("a key id is"));
    assert!(book.set_slot("car", "horn", false, bound(&"a".repeat(33))).is_err());
    assert!(book.flush().is_empty());
    drop(book);
    assert!(root.join("car/actions.bin").is_file());
    let again = SettingsBook::new();
    again.add_actions("car", actions, Some(&root), shown("car")).unwrap();
    let slots = &again.package_actions()[0].slots;
    assert_eq!(slots[0], (bound("num_7"), bound("pad:ls")));
    assert_eq!(slots[1], (Slot::Cleared, Slot::Untouched));
    again.add_actions("car", vec![action("horn", None)], Some(&root), shown("car")).unwrap();
    again.set_slot("car", "horn", true, Slot::Untouched).unwrap();
    drop(again);
    let third = SettingsBook::new();
    let two = vec![action("horn", None), action("lights", None)];
    third.add_actions("car", two, Some(&root), shown("car")).unwrap();
    let slots = &third.package_actions()[0].slots;
    assert_eq!(slots[0], (bound("num_7"), Slot::Untouched));
    assert_eq!(slots[1], (Slot::Untouched, Slot::Untouched), "the dropped action's slots are gone");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn another_folders_package_waits_for_the_one_in() {
    let (local, server) = (folder("local"), folder("server"));
    let book = SettingsBook::new();
    book.add_actions("car", vec![action("horn", None)], Some(&local), shown("car")).unwrap();
    book.set_slot("car", "horn", false, bound("b")).unwrap();
    let refused = book.add_actions("car", vec![action("boost", None)], Some(&server), shown("server car")).unwrap_err();
    assert!(refused.contains("another storage folder"), "{refused}");
    assert!(book.release_actions("car").is_none(), "its last binding was queued");
    assert!(book.package_actions().is_empty());
    book.add_actions("car", vec![action("boost", None)], Some(&server), shown("server car")).unwrap();
    let all = book.package_actions();
    assert_eq!((all[0].title.as_str(), all[0].actions[0].id.as_str(), all[0].order), ("SERVER CAR", "boost", 2));
    assert_eq!(all[0].slots[0], (Slot::Untouched, Slot::Untouched), "the server's resource has slots of its own");
    assert!(book.release_actions("car").is_none());
    assert!(book.release_actions("car").is_none(), "nothing in: nothing to say");
    book.add_actions("car", vec![action("horn", None)], Some(&local), shown("car")).unwrap();
    assert_eq!(book.package_actions()[0].slots[0], (bound("b"), Slot::Untouched));
    drop(book);
    for r in [local, server] {
        let _ = std::fs::remove_dir_all(&r);
    }
}

#[test]
fn the_binding_is_the_games_reading() {
    let book = SettingsBook::new();
    book.add_actions("car", vec![action("horn", None)], None, shown("car")).unwrap();
    assert_eq!(book.binding("car", "horn").unwrap(), Bound::default());
    let reading = Bound { key: Some(("m".into(), "M".into())), pad: Some(("pad:ls".into(), "Pad LS".into())) };
    book.set_bound("car", vec![reading.clone()]).unwrap();
    assert_eq!(book.binding("car", "horn").unwrap(), reading);
    assert!(book.set_bound("car", vec![]).unwrap_err().contains("0 bindings for 1 actions"));
    assert!(book.binding("car", "lights").unwrap_err().contains("no action of this id"));
    assert!(book.binding("bus", "horn").unwrap_err().contains("declares no actions"));
    assert!(book.set_slot("car", "horn", false, bound("m")).unwrap_err().contains("cannot be kept"));
}

#[test]
fn a_stored_entry_of_another_shape_is_untouched() {
    let root = folder("shape");
    let mut store = Store::open_file(&root, "car", StoreFile::Actions, &ACTIONS_CAPS);
    let odd = NetValue::Table(vec![(NetValue::String(b"key".to_vec()), NetValue::Number(3.0))]);
    store.set("horn", Some(&odd), &ACTIONS_CAPS).unwrap();
    let bad = NetValue::Table(vec![(NetValue::String(b"key".to_vec()), NetValue::String(b"Num 7".to_vec()))]);
    store.set("lights", Some(&bad), &ACTIONS_CAPS).unwrap();
    let ok = NetValue::Table(vec![(NetValue::String(b"pad".to_vec()), NetValue::String(b"pad:up".to_vec()))]);
    store.set("wipers", Some(&ok), &ACTIONS_CAPS).unwrap();
    let (dir, bytes) = store.snapshot().unwrap();
    write_file(&dir, StoreFile::Actions, &bytes).unwrap();
    let book = SettingsBook::new();
    let actions = vec![action("horn", None), action("lights", None), action("wipers", None)];
    book.add_actions("car", actions.clone(), Some(&root), shown("car")).unwrap();
    let slots = &book.package_actions()[0].slots;
    assert_eq!(slots[0], (Slot::Untouched, Slot::Untouched));
    assert_eq!(slots[1], (Slot::Untouched, Slot::Untouched));
    assert_eq!(slots[2], (Slot::Untouched, bound("pad:up")));
    drop(book);
    std::fs::write(root.join("car/actions.bin"), b"AVACTN\x00\x01 truncated").unwrap();
    let book = SettingsBook::new();
    book.add_actions("car", actions, Some(&root), shown("car")).unwrap();
    assert!(book.set_slot("car", "horn", false, bound("m")).unwrap_err().contains("does not read back"));
    let _ = std::fs::remove_dir_all(&root);
}
