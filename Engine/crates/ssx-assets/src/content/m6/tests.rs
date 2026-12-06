use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ssx_content::strings::Lang;
use ssx_content::{Asset, ContentId, Layer, MemorySource};

use super::super::store::GameContent;

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn texts(pairs: &[(Lang, &str)]) -> Asset {
    let m: BTreeMap<Lang, String> = pairs.iter().map(|(l, t)| (*l, t.to_string())).collect();
    Asset::Value(Arc::new(m))
}

fn store(key: &str, mounts: Vec<(i32, MemorySource)>) -> Arc<GameContent> {
    let root = std::env::temp_dir().join(format!("ssx-modtitle-{key}-{}-absent", std::process::id()));
    let content = GameContent::of(&root);
    let mut r = content.registry.write().unwrap();
    for (priority, source) in mounts {
        r.mount(Layer::ClientMods, priority, Box::new(source));
    }
    drop(r);
    content
}

fn shown(content: &GameContent, lang: Lang, titles: &BTreeSet<ContentId>, key: &str) -> Option<(String, String)> {
    let all = content.merged_strings(lang, titles);
    all.into_iter().find(|s| s.key == key).map(|s| (s.text, s.source))
}

#[test]
fn a_title_breaking_the_title_rule_is_passed_over_for_the_next_text() {
    let race = id("evtitle:string/race");
    let own = MemorySource::new("evtitle")
        .with(race.clone(), texts(&[(Lang::En, "Race"), (Lang::De, "<b>Rennen</b>"), (Lang::Fr, "Descente")]));
    let translation = MemorySource::new("evtrans")
        .with(race.clone(), texts(&[(Lang::De, "Abfahrt\nzwei"), (Lang::Fr, "Course"), (Lang::Es, "Carrera")]));
    let content = store("merge", vec![(0, own), (1, translation)]);
    let titles: BTreeSet<ContentId> = [race.clone()].into();
    let key = race.as_str();
    let pair = |t: &str, s: &str| Some((t.to_string(), s.to_string()));
    assert_eq!(shown(&content, Lang::De, &titles, key), pair("Race", "evtitle"));
    assert_eq!(shown(&content, Lang::Fr, &titles, key), pair("Course", "evtrans"));
    assert_eq!(shown(&content, Lang::Es, &titles, key), pair("Carrera", "evtrans"));
    assert_eq!(shown(&content, Lang::Ja, &titles, key), pair("Race", "evtitle"));
    assert_eq!(shown(&content, Lang::En, &titles, key), pair("Race", "evtitle"));
    assert_eq!(shown(&content, Lang::De, &BTreeSet::new(), key), pair("Abfahrt\nzwei", "evtrans"));
    assert_eq!(content.title_text(&race), Ok("Race".to_string()));
}

#[test]
fn a_title_needs_an_english_text_the_title_rule_lets_the_game_show() {
    let (bad, none, long) = (id("evtitle:string/bad"), id("evtitle:string/none"), id("evtitle:string/long"));
    let own = MemorySource::new("evtitle")
        .with(bad.clone(), texts(&[(Lang::En, "<b>Bad</b>")]))
        .with(none.clone(), texts(&[(Lang::De, "Nur Deutsch")]))
        .with(long.clone(), texts(&[(Lang::En, &"x".repeat(65))]));
    let translation = MemorySource::new("evtrans").with(bad.clone(), texts(&[(Lang::En, "tab\there")]));
    let content = store("english", vec![(0, own), (1, translation)]);
    let why = content.title_text(&bad).unwrap_err();
    assert!(why.contains("evtrans's English text: a title holds the control or format character U+0009"), "{why}");
    assert!(why.contains("evtitle's English text: a title is plain text: a markup tag at byte 0"), "{why}");
    let why = content.title_text(&none).unwrap_err();
    assert!(why.contains("no English text of it (strings/en.toml: `none = \"…\"`)"), "{why}");
    let why = content.title_text(&long).unwrap_err();
    assert!(why.contains("at most 64 characters and 256 bytes (65, 65)"), "{why}");
    assert!(content.title_text(&id("evtitle:string/unknown")).unwrap_err().contains("no English text"));
}
