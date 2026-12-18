use ssx_content::manifest::{ControlKind, SettingControl, SettingsPage};

use super::*;

fn page(max: f64) -> SettingsPage {
    let control = |name: &str, kind, default| SettingControl { name: name.into(), label: name.into(), kind, default };
    SettingsPage {
        controls: vec![
            control("hud", ControlKind::Toggle, toml::Value::Boolean(true)),
            control("scale", ControlKind::Slider { min: 0.5, max, step: 0.1 }, toml::Value::Float(1.0)),
        ],
    }
}

fn shown(name: &str) -> (String, String) {
    (name.to_uppercase(), "1.0.0".into())
}

fn folder(test: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("ssx-script-book-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn a_page_without_a_script_keeps_its_values() {
    let root = folder("keep");
    let book = SettingsBook::new();
    book.add("plain", page(2.0), Some(&root), Owner::Game, shown("plain")).unwrap();
    let pages = book.pages();
    assert_eq!(pages.len(), 1);
    assert_eq!((pages[0].title.as_str(), pages[0].about.as_str()), ("PLAIN", "1.0.0"));
    let manifest = [("hud".to_string(), toml::Value::Boolean(true)), ("scale".to_string(), toml::Value::Float(1.0))];
    assert_eq!(pages[0].values, manifest);
    let before = book.serial();
    assert_eq!(book.set("plain", "scale", &toml::Value::Float(1.3)).unwrap(), NetValue::Number(1.3));
    assert!(book.serial() > before, "a value set moves the serial");
    assert!(book.set("plain", "scale", &toml::Value::Float(1.35)).unwrap_err().contains("step"));
    assert!(book.set("plain", "hud", &toml::Value::Integer(1)).is_err());
    assert!(book.set("plain", "nope", &toml::Value::Boolean(true)).is_err());
    assert!(book.set("other", "hud", &toml::Value::Boolean(true)).unwrap_err().contains("no settings page"));
    assert!(book.flush().is_empty());
    drop(book);
    assert!(root.join("plain/settings.bin").is_file());
    let again = SettingsBook::new();
    again.add("plain", page(2.0), Some(&root), Owner::Game, shown("plain")).unwrap();
    assert_eq!(again.values("plain"), [("scale".to_string(), toml::Value::Float(1.3))]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_hosts_pages_go_and_the_games_stay() {
    let root = folder("owners");
    let book = SettingsBook::new();
    book.add("mine", page(2.0), Some(&root), Owner::Game, shown("mine")).unwrap();
    book.add("theirs", page(2.0), Some(&root), Owner::Host, shown("theirs")).unwrap();
    book.set("mine", "scale", &toml::Value::Float(1.5)).unwrap();
    book.set("theirs", "hud", &toml::Value::Boolean(false)).unwrap();
    book.add("mine", page(2.0), Some(&root), Owner::Host, shown("mine")).unwrap();
    assert_eq!(book.release("mine"), None);
    assert_eq!(book.release("theirs"), None);
    let names: Vec<String> = book.pages().into_iter().map(|p| p.package).collect();
    assert_eq!(names, ["mine"]);
    book.add("mine", page(1.25), Some(&root), Owner::Host, shown("mine")).unwrap();
    assert!(book.values("mine").is_empty(), "1.5 is beyond the changed page's slider");
    let elsewhere = root.join("server");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let refused = book.add("mine", page(2.0), Some(&elsewhere), Owner::Host, shown("mine")).unwrap_err();
    assert!(refused.contains("another storage folder"), "{refused}");
    book.add("theirs", page(2.0), Some(&root), Owner::Host, shown("theirs")).unwrap();
    assert_eq!(book.values("theirs"), [("hud".to_string(), toml::Value::Boolean(false))]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_page_without_storage_refuses_values() {
    let book = SettingsBook::new();
    book.add("nowhere", page(2.0), None, Owner::Game, shown("nowhere")).unwrap();
    assert_eq!(book.pages().len(), 1);
    let e = book.set("nowhere", "hud", &toml::Value::Boolean(false)).unwrap_err();
    assert!(e.contains("cannot be kept"), "{e}");
}
