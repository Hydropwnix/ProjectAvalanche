use std::collections::BTreeSet;

use super::{DROPS, EVENT_TYPES, EXPLORE, Row, Table, VERSION, check, missing_from, slug};

#[test]
fn slugs_are_lower_case_words() {
    let none = BTreeSet::new();
    assert_eq!(slug(Some("Vorassay: The Wall"), 1, &none), "vorassay-the-wall");
    assert_eq!(slug(Some("  Mt. Kilimanjaro  "), 1, &none), "mt-kilimanjaro");
    assert_eq!(slug(Some("Éclair"), 1, &none), "clair");
    assert_eq!(slug(None, 0x00ab_cdef, &none), "00abcdef");
    assert_eq!(slug(Some("!!!"), 0x10, &none), "00000010");
}

#[test]
fn a_taken_slug_gets_the_key() {
    let taken: BTreeSet<String> = ["the-wall".to_string()].into();
    assert_eq!(slug(Some("The Wall"), 0x0102_0304, &taken), "the-wall-01020304");
}

fn row(key: u32, drop_type: i32, event: i64, named: bool) -> Row {
    let text = |s: &str| named.then(|| s.to_string());
    Row {
        key,
        slug: format!("{key:08x}"),
        name: text("n"),
        peak: text("p"),
        region: text("r"),
        ge: key,
        drop_type,
        event,
    }
}

fn disc_like() -> Vec<Row> {
    let mut rows = Vec::new();
    let mut key = 0;
    for (event, &n) in EVENT_TYPES.iter().enumerate() {
        for _ in 0..n {
            let drop_type = if rows.iter().filter(|r: &&Row| r.drop_type == 0).count() < EXPLORE { 0 } else { 3 };
            rows.push(row(key, drop_type, event as i64, true));
            key += 1;
        }
    }
    rows
}

#[test]
fn the_disc_counts_pass() {
    let rows = disc_like();
    assert_eq!(rows.len(), DROPS);
    check(&rows).unwrap();
}

#[test]
fn other_counts_fail() {
    let mut rows = disc_like();
    rows.pop();
    assert!(check(&rows).is_err());
    let mut rows = disc_like();
    rows[0].event = 8;
    assert!(check(&rows).is_err());
    let mut rows = disc_like();
    rows[0].event = 1;
    assert!(check(&rows).is_err(), "event type counts moved");
    let mut rows = disc_like();
    rows[0].drop_type = 1;
    assert!(check(&rows).is_err(), "152 Explore boards");
}

#[test]
fn an_unnamed_explore_board_fails() {
    let mut rows = disc_like();
    rows[5].peak = None;
    assert!(check(&rows).is_err());
    let mut rows = disc_like();
    let last = rows.len() - 1;
    rows[last].name = None;
    check(&rows).unwrap();
}

#[test]
fn the_service_tables_keys_are_compared() {
    let table = Table { version: VERSION, drops: vec![row(0x00535D34, 0, 2, true), row(0x0066C699, 0, 6, true)] };
    let service = "pub(super) static DROPS: &[Drop] = &[
    Drop { key: 0x00535D34, drop_type: 0, event_type: 2, ghosts: true },
    Drop { key: 0x0066C699, drop_type: 0, event_type: 6, ghosts: true },
    Drop { key: 0x00EC7CE5, drop_type: 0, event_type: 6, ghosts: true },
    Drop { key: 0xZZ, drop_type: 0 },
];
";
    assert_eq!(missing_from(&table, service), (vec![0x00EC_7CE5], 3));
}
