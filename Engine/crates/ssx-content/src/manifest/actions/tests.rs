use std::path::Path;

use super::*;
use crate::manifest::{Manifest, ManifestError};

fn parse(text: &str) -> Result<Manifest, ManifestError> {
    Manifest::parse(text, Path::new("pkg/resource.toml"))
}

fn with_api(api: u32, extra: &str) -> String {
    format!("[resource]\nname = \"pkg\"\nversion = \"0.1.0\"\napi = {api}\n{extra}")
}

fn errors(text: &str) -> Vec<String> {
    let e = parse(text).unwrap_err();
    e.diagnostics.iter().map(|d| format!("{}:{}: {}", d.line, d.column, d.message)).collect()
}

#[test]
fn actions_in_the_files_order() {
    let m = parse(&with_api(
        2,
        "[actions.zoom]\ntitle = \"Zoom\"\nkey = \"num_7\"\n\
         [actions.horn]\ntitle = \"Horn\"\ndescription = \"Honks.\\nLoud.\"\n\
         [actions.\"lights.on\"]\ntitle = \"Lights\"\nkey = \"comma\"\n",
    ))
    .unwrap();
    let ids: Vec<&str> = m.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["zoom", "horn", "lights.on"]);
    assert_eq!(m.actions[0].key.as_deref(), Some("num_7"));
    assert_eq!(
        m.actions[1],
        Action { id: "horn".into(), title: "Horn".into(), description: "Honks.\nLoud.".into(), key: None }
    );
    assert_eq!(m.actions[2].key.as_deref(), Some("comma"));
    assert_ne!(m.positions.actions, (0, 0));
    let m = parse(&with_api(2, "")).unwrap();
    assert!(m.actions.is_empty() && m.positions.actions == (0, 0));
}

#[test]
fn a_bad_action_is_refused_with_its_line() {
    let e = errors(&with_api(1, "[actions.zoom]\ntitle = \"Zoom\"\n"));
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].starts_with("5:2: [actions]: a declaration of API level 2 (this package states api = 1)"), "{e:?}");
    let e = errors(&with_api(2, "[actions.zoom]\ntitle = \"Zoom\"\npad = \"lb\"\n"));
    assert!(e[0].starts_with("7:1:") && e[0].contains("unknown field"), "{e:?}");
    let e = errors(&with_api(2, "[actions.zoom]\nkey = \"m\"\n"));
    assert!(e[0].contains("missing field `title`"), "{e:?}");
    let e = errors(&with_api(2, "[actions._zoom]\ntitle = \"Zoom\"\n"));
    assert!(e[0].starts_with("5:10: [actions] \"_zoom\": an id is 1 to 64"), "{e:?}");
    let e = errors(&with_api(2, "[actions.Zoom]\ntitle = \"Zoom\"\n"));
    assert!(e[0].contains("not starting with _"), "{e:?}");
    let e = errors(&with_api(2, &format!("[actions.{}]\ntitle = \"Zoom\"\n", "z".repeat(65))));
    assert!(e[0].contains("an id is 1 to 64"), "{e:?}");
    let e = errors(&with_api(2, "[actions.zoom]\ntitle = \"  \"\n"));
    assert!(e[0].contains("title: 1 to 64 characters on one line"), "{e:?}");
    let e = errors(&with_api(2, &format!("[actions.zoom]\ntitle = \"{}\"\n", "é".repeat(65))));
    assert!(e[0].contains("title: 1 to 64"), "{e:?}");
    assert!(parse(&with_api(2, &format!("[actions.zoom]\ntitle = \"{}\"\n", "é".repeat(64)))).is_ok());
    let e = errors(&with_api(2, "[actions.zoom]\ntitle = \"Zo\\nom\"\n"));
    assert!(e[0].contains("on one line"), "{e:?}");
    let e = errors(&with_api(2, "[actions.zoom]\ntitle = \"Zoom\"\ndescription = \"a\\nb\\nc\\nd\\ne\"\n"));
    assert!(e[0].contains("at most 256 characters in 4 lines"), "{e:?}");
    let e = errors(&with_api(2, &format!("[actions.zoom]\ntitle = \"Zoom\"\ndescription = \"{}\"\n", "x".repeat(257))));
    assert!(e[0].contains("at most 256 characters"), "{e:?}");
    let e = errors(&with_api(2, "[actions.zoom]\ntitle = \"Zoom\"\ndescription = \"a\\tb\"\n"));
    assert!(e[0].contains("no control characters"), "{e:?}");
    for taken in ["k", "escape", "f1", "f9", "h", ",", "num_8", "num_5", "tab", "delete"] {
        let e = errors(&with_api(2, &format!("[actions.zoom]\ntitle = \"Zoom\"\nkey = \"{taken}\"\n")));
        assert!(e[0].starts_with("5:10:") && e[0].contains("is not a key the game leaves free (f2, f3"), "{e:?}");
    }
    let e = errors(&with_api(
        2,
        "[actions.zoom]\ntitle = \"Zoom\"\nkey = \"m\"\n[actions.horn]\ntitle = \"Horn\"\nkey = \"m\"\n",
    ));
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].starts_with("10:7: [actions] \"horn\": key \"m\" is suggested by \"zoom\" already"), "{e:?}");
    let many: String = (0..=MAX_ACTIONS).map(|i| format!("[actions.a{i}]\ntitle = \"A\"\n")).collect();
    let e = errors(&with_api(2, &many));
    assert!(e[0].contains("[actions]: 33 actions (at most 32)"), "{e:?}");
    let enough: String = (0..MAX_ACTIONS).map(|i| format!("[actions.a{i}]\ntitle = \"A\"\n")).collect();
    assert_eq!(parse(&with_api(2, &enough)).unwrap().actions.len(), MAX_ACTIONS);
}

#[test]
fn the_suggestable_keys_are_unique_key_ids() {
    let mut seen = std::collections::BTreeSet::new();
    for k in SUGGESTABLE_KEYS {
        assert!(seen.insert(*k), "{k} twice");
        assert!(
            (1..=32).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "{k}"
        );
    }
    assert_eq!(SUGGESTABLE_KEYS.len(), 49);
    assert!(valid_id("a") && valid_id("lights.on-2_x") && !valid_id("") && !valid_id("_x") && !valid_id("A"));
}

#[test]
fn a_suggested_menu_input_is_refused_at_its_place() {
    for (key, what) in [
        ("up", "a menu input (the game's screens read it)"),
        ("space", "a menu input (the game's screens read it)"),
        ("enter", "a menu input (the game's screens read it)"),
        ("page_down", "a menu input (the game's screens read it)"),
        ("f", "a menu input (the game's screens read it)"),
        ("pad:rs", "a pad button, which the game's screens read"),
        ("pad:start", "a pad button, which the game's screens read"),
        ("pad:nonsense", "a pad button, which the game's screens read"),
    ] {
        let e = errors(&with_api(2, &format!("[actions.open]\ntitle = \"Open\"\nkey = \"{key}\"\n")));
        let want = format!(
            "7:7: [actions] \"open\": key \"{key}\" is {what}; a package suggests no menu input: only the player \
             binds one, on the Controls page"
        );
        assert_eq!(e, [want]);
    }
    assert!(parse(&with_api(2, "[actions.open]\ntitle = \"Open\"\nkey = \"num_7\"\n")).is_ok());
}

#[test]
fn the_menu_keys_are_key_ids_no_package_suggests() {
    let mut seen = std::collections::BTreeSet::new();
    for k in MENU_KEYS {
        assert!(seen.insert(*k), "{k} twice");
        assert!(k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{k}");
        assert!(!SUGGESTABLE_KEYS.contains(k) && menu_input(k).is_some(), "{k}");
    }
    assert_eq!(MENU_KEYS.len(), 21);
    assert!(SUGGESTABLE_KEYS.iter().all(|k| menu_input(k).is_none()));
    assert!(menu_input("pad:a").is_some() && menu_input("k").is_none() && menu_input("pad").is_none());
}

#[test]
fn mod_check_refuses_a_suggested_menu_input_at_its_place() {
    let d = crate::test_dir::TestDir::new("check-menu-input");
    let head = "[resource]\nname = \"pack\"\nversion = \"1.0.0\"\napi = 2\n[scripts]\nclient = [\"c.luau\"]\n";
    d.write("resource.toml", &format!("{head}[actions.open]\ntitle = \"Open\"\nkey = \"pad:rs\"\n"));
    d.write("c.luau", "print('hi')\n");
    let c = crate::check::check_package(&d.0, &crate::texture::Limits::default());
    let errors: Vec<String> = c
        .findings
        .iter()
        .filter(|f| f.severity == crate::check::Severity::Error)
        .map(|f| format!("{}:{}:{}: {}", f.file, f.line, f.column, f.message))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("resource.toml:9:7: [actions] \"open\": key \"pad:rs\" is a pad button"),
        "{errors:?}"
    );
}
