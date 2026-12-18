use serde_json::{Map, Value as Json};

use crate::args::Args;
use crate::settings::Settings;

const MANIFEST: &str = include_str!("../../../../recomplauncher.json");

fn manifest() -> Json {
    serde_json::from_str(MANIFEST).expect("recomplauncher.json is JSON")
}

fn rl_set(file: &mut Map<String, Json>, key: &str, value: &str) {
    let v = serde_json::from_str::<Json>(value).unwrap_or(Json::String(value.into()));
    let parts: Vec<&str> = key.split('/').collect();
    let (last, path) = parts.split_last().expect("a key");
    let mut obj = file;
    for p in path {
        let e = obj.entry(p.to_string()).or_insert_with(|| Json::Object(Map::new()));
        if !e.is_object() {
            *e = Json::Object(Map::new());
        }
        obj = e.as_object_mut().expect("an object");
    }
    obj.insert(last.to_string(), v);
}

fn rl_get(file: &Map<String, Json>, key: &str) -> Option<String> {
    let mut parts = key.split('/');
    let mut v = file.get(parts.next()?)?;
    for p in parts {
        v = v.get(p)?;
    }
    Some(v.to_string())
}

fn written(settings: &Settings) -> Map<String, Json> {
    match serde_json::to_value(settings).expect("the settings serialize") {
        Json::Object(m) => m,
        other => panic!("not an object: {other}"),
    }
}

fn round_trip(base: &Settings, key: &str, value: &str) {
    let mut file = written(base);
    rl_set(&mut file, key, value);
    let read = Settings::from_object(&file);
    assert!(
        read.notes.is_empty() && read.display_notes.is_empty(),
        "{key} = {value}: {:?} {:?}",
        read.notes,
        read.display_notes
    );
    assert_eq!(rl_get(&written(&read), key).as_deref(), Some(value), "{key} = {value} read back");
}

#[test]
fn every_setting_is_the_launchers_own() {
    let m = manifest();
    let defaults = written(&Settings::default());
    assert_eq!(m["config"][0]["file"][0]["path"], "{data}/settings.json");
    assert_eq!(Settings::path().file_name().and_then(|n| n.to_str()), Some("settings.json"));
    let rows = m["settings"].as_array().expect("settings");
    assert!(!rows.is_empty());
    for row in rows {
        let id = row["id"].as_str().expect("an id");
        let defaults_row = row["defaults"].as_object().expect("defaults");
        for (key, value) in defaults_row {
            assert_eq!(rl_get(&defaults, key).as_deref(), value.as_str(), "{id}: the default of {key}");
        }
        if let Some(slider) = row.get("slider") {
            let key = slider["key"].as_str().expect("a key");
            use ssx_assets::port_options::ViewDistance;
            assert_eq!(key, "view_distance", "{id}: the one slider the launcher has");
            let (min, max, step) = (slider["min"].as_u64(), slider["max"].as_u64(), slider["step"].as_u64());
            assert_eq!(
                (min, max, step),
                (Some(ViewDistance::MIN.into()), Some(ViewDistance::MAX.into()), Some(ViewDistance::STEP.into()))
            );
            let mut v = ViewDistance::MIN;
            while v <= ViewDistance::MAX {
                round_trip(&Settings::default(), key, &v.to_string());
                v += ViewDistance::STEP;
            }
            continue;
        }
        let choices = row["choices"].as_array().expect("choices");
        let mut seen = Vec::new();
        for choice in choices {
            let set = choice["set"].as_object().expect("set");
            assert_eq!(set.keys().collect::<Vec<_>>(), defaults_row.keys().collect::<Vec<_>>(), "{id}: one key");
            for (key, value) in set {
                let value = value.as_str().expect("a value as text");
                round_trip(&Settings::default(), key, value);
                seen.push(value.to_owned());
            }
        }
        let distinct: std::collections::HashSet<_> = seen.iter().collect();
        assert_eq!(
            distinct.len(),
            seen.len(),
            "{id}: each choice its own value (RecompLauncher shows the first that matches)"
        );
        let default = defaults_row.values().next().and_then(Json::as_str).expect("a default");
        assert!(seen.iter().any(|v| v == default), "{id}: the default is a choice");
    }
}

#[test]
fn the_command_lines_are_the_launchers() {
    let m = manifest();
    for part in ["prepare", "start"] {
        let programs: Vec<&str> = m[part]["program"].as_array().unwrap().iter().filter_map(Json::as_str).collect();
        assert_eq!(programs, ["Project Avalanche.exe", env!("CARGO_BIN_NAME")], "{part}: the packages' names");
    }
    let image = "/games/SSX (2012).iso";
    let words: Vec<String> = m["prepare"]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap().replace("{input:game}", image))
        .collect();
    let prepare = Args::parse(&words).expect("prepare's words");
    assert!(prepare.prepare && prepare.game == Some(image.into()), "{prepare:?}");
    let words: Vec<&str> = m["start"]["args"].as_array().unwrap().iter().filter_map(Json::as_str).collect();
    let start = Args::parse(&words).expect("start's words");
    assert!(start.play && !start.no_update_check, "the update check stays on under RecompLauncher (a notice)");
    assert!(m["prepare"].get("done").is_none());
    assert_eq!(m["prepare"]["keeps_copy"], false);
    assert!(
        m["prepare"].get("env").is_none() && m["start"].get("env").is_none(),
        "RECOMPLAUNCHER_DATA names the folder"
    );
}

#[test]
fn saves_title_and_exit_codes() {
    let m = manifest();
    let profiles = format!("{{data}}/{}", ssx_assets::profiles::PROFILES_DIR);
    assert_eq!(m["saves"], serde_json::json!([profiles]));
    assert_eq!(m["folders"]["saves"][0]["path"], profiles.as_str());
    assert_eq!(m["folders"]["logs"][0]["path"], "{data}");
    assert!(crate::jobs::GAME_LOG.ends_with(".log"), "RecompLauncher shows the newest .log of logs");
    let title = format!("{:08X}", ssx_assets::content::dlc::DLC_TITLE);
    assert_eq!(m["inputs"][0]["check"]["ids"], serde_json::json!([title]));
    let codes: Vec<i32> = m["exit_codes"].as_object().unwrap().keys().map(|k| k.parse().unwrap()).collect();
    assert_eq!(codes, [0, 1, crate::exit::REFUSED, crate::exit::APP_FOLDER]);
    assert_eq!(m["exit_codes"]["0"], "ok");
    assert_eq!(m["looks"]["allowed"], false);
    assert!(m["looks"]["reason"].as_str().is_some_and(|r| !r.is_empty()));
}
