use super::*;
use crate::game::loc::Language;

fn named(name: &str, title: &str) -> Named {
    Named { name: name.into(), title: title.into() }
}

fn offer(new: &str, olds: &[&str]) -> Offer {
    Offer {
        new: named(new, "Merged Menus"),
        olds: olds.iter().map(|o| named(o, "")).collect(),
        moves: Moves { stored: 5, profile_stored: 2, entries: 3, files: 4 },
        left: Vec::new(),
        refused: None,
    }
}

fn up() -> Mods {
    Mods { active: true, ..Default::default() }
}

fn loc() -> Localization {
    let mut loc = Localization::empty(Language::English);
    let strings: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../../../../../../../assets/fe/strings/eng_us.json")).expect("strings");
    for (k, v) in strings.iter().filter(|(k, _)| k.starts_with("TXT_AVA_MODS_SUCCESSION")) {
        loc.add_port_string(k, v.as_str().expect("a text")).expect("a string");
    }
    loc
}

#[test]
fn each_offer_is_asked_once_and_only_a_yes_is_queued() {
    let mut m = up();
    set_offers(&mut m, vec![offer("merged", &["old_a", "old_b", "old_c"]), offer("other", &["old_d"])]);
    assert!(m.listed(), "an offer makes the Mods entry");
    assert_eq!(next(&mut m, false, 0), None, "a nav event pending");
    assert_eq!(next(&mut m, true, 1), None, "a popup is up");
    m.active = false;
    assert_eq!(next(&mut m, true, 0), None, "the Mods list is not up");
    m.active = true;
    let Some(Raise::Ask(first)) = next(&mut m, true, 0) else { panic!("asked") };
    assert_eq!(first.new.name, "merged");
    assert_eq!(next(&mut m, true, 0), None, "one question at a time");
    assert_eq!(
        answer(&mut m, false),
        Some(Some(("merged".into(), vec!["old_a".into(), "old_b".into(), "old_c".into()])))
    );
    assert!(m.successions.answers.is_empty(), "a no queues nothing");
    assert_eq!(m.successions.offers.len(), 2, "both run as before");
    let Some(Raise::Ask(second)) = next(&mut m, true, 0) else { panic!("asked") };
    assert_eq!(second.new.name, "other");
    assert_eq!(answer(&mut m, true), Some(Some(("other".into(), vec!["old_d".into()]))));
    assert_eq!(m.successions.answers, [Answer { new: "other".into(), olds: vec!["old_d".into()] }]);
    assert_eq!(next(&mut m, true, 0), None, "each asked once this session");
    assert_eq!(answer(&mut m, true), None, "no question up: an action row's confirmation");
    set_offers(&mut m, vec![offer("merged", &["old_a"])]);
    assert_eq!(next(&mut m, true, 0), None, "handed again: still answered this session");
}

#[test]
fn a_refused_move_is_told_and_the_offers_are_capped() {
    let mut m = up();
    let mut refused = offer("merged", &["old_a"]);
    refused.refused = Some("old_a:user/image/logo and merged:user/image/logo would be one file".into());
    set_offers(&mut m, vec![refused.clone(), offer("merged", &["old_b"])]);
    assert_eq!(m.successions.offers().len(), 1, "a new package once");
    assert_eq!(next(&mut m, true, 0), Some(Raise::Tell(refused)));
    assert_eq!(m.successions.asking, None);
    let many: Vec<Offer> = (0..MAX_OFFERS + 5).map(|i| offer(&format!("p{i}"), &["old"])).collect();
    set_offers(&mut m, many);
    assert_eq!(m.successions.offers().len(), MAX_OFFERS);
    assert!(matches!(next(&mut m, true, 0), Some(Raise::Ask(_))));
    set_offers(&mut m, Vec::new());
    assert_eq!(answer(&mut m, true), None, "taken back: the answer is no question's");
    assert!(m.successions.answers.is_empty() && !m.listed());
}

#[test]
fn the_question_names_both_packages_and_what_moves() {
    let mut l = loc();
    let mut o = offer("merged", &["old_a", "old_b"]);
    o.left = ["old_a: best", "old_a: runs", "old_b: user/image/x", "old_b: user/image/y"].map(String::from).to_vec();
    assert_eq!(
        body(&o, &mut l),
        "Merged Menus (merged) replaces old_a, old_b. Move their data to it and switch them off? It \
         moves 5 stored values, 2 of this profile's, 3 profile entries and 4 of your files, at the next start of the \
         game. No room for these, which stay: old_a: best, old_a: runs, old_b: user/image/x, 1 more."
    );
    o.moves = Moves::default();
    o.left.clear();
    assert!(body(&o, &mut l).ends_with("switch them off? They have no data to move."));
    o.refused = Some("the stored value best of old_b and of merged would be one (storage.bin)".into());
    assert_eq!(
        body(&o, &mut l),
        "Merged Menus (merged) replaces old_a, old_b, but their data cannot move: the stored value \
         best of old_b and of merged would be one (storage.bin). Nothing changes."
    );
}
