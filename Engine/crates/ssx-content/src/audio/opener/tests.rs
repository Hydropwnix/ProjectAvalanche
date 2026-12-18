use super::*;
use crate::audio::music::{MusicDef, parse_toml};
use crate::profile_state::{MAX_ENTRIES, MAX_FIELDS, MAX_FILE_BYTES};

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn day(s: &str) -> Day {
    Day::parse(s).unwrap()
}

#[test]
fn a_day_is_a_calendar_day() {
    assert_eq!(day("2026-12-12").to_string(), "2026-12-12");
    assert_eq!(day("2024-02-29").to_string(), "2024-02-29");
    assert_eq!(day("0001-01-01").to_string(), "0001-01-01");
    for bad in [
        "2026-12-32",
        "2025-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-00-10",
        "0000-01-01",
        "2026-1-01",
        "2026/12/12",
        "+026-12-12",
        "2026-12-12 ",
        "２０２６-12-12",
        "",
        "99999-01-01",
    ] {
        assert_eq!(Day::parse(bad), None, "{bad:?}");
    }
    assert!(Day::new(2000, 2, 29).is_some() && Day::new(2100, 2, 29).is_none());
    assert!(day("2026-12-11") < day("2026-12-12") && day("2026-12-12") < day("2027-01-01"));
}

#[test]
fn the_rules_follow_their_marks() {
    let (song, today) = (id("tunes:music/list/1"), day("2026-12-12"));
    let mut st = ModState::default();
    let marks =
        |st: &ModState, session: &[&ContentId]| Marks::read(st, today, session.iter().map(|k| (*k).clone()).collect());
    for rule in Opener::ALL {
        assert!(marks(&st, &[]).due(&song, rule), "{rule:?} before any mark");
    }
    assert!(mark(&mut st, &song, Opener::Once, today));
    assert!(!marks(&st, &[]).due(&song, Opener::Once));
    assert!(marks(&st, &[]).due(&song, Opener::Day), "a once mark is not a day mark");
    assert!(mark(&mut st, &song, Opener::Day, today));
    assert!(!marks(&st, &[]).due(&song, Opener::Day));
    assert!(Marks::read(&st, day("2026-12-13"), BTreeSet::new()).due(&song, Opener::Day), "the next day");
    assert!(!marks(&st, &[&song]).due(&song, Opener::Session));
    let before = st.clone();
    assert!(mark(&mut st, &id("tunes:music/other"), Opener::Session, today));
    assert_eq!(st, before);
    let text = st.write();
    assert!(text.contains("opener_day = \"2026-12-12\"") && text.contains("opener_played = true"), "{text}");
    assert_eq!(ModState::parse(text.as_bytes()).unwrap(), st);
}

#[test]
fn damaged_and_future_marks_count_as_none() {
    let text = "format = 1\n[\"a:music/one\"]\nopener_played = 3\nopener_day = \"tomorrow\"\n\
                [\"b:music/two\"]\nopener_day = \"2999-01-01\"\nopener_played = false\n\
                [\"c:map/m\"]\nopener_day = 20261212\n";
    let mut st = ModState::parse(text.as_bytes()).unwrap();
    let today = day("2026-12-12");
    let m = Marks::read(&st, today, BTreeSet::new());
    assert_eq!(m.damaged.len(), 3, "{:?}", m.damaged);
    for (key, rule) in [("a:music/one", Opener::Once), ("a:music/one", Opener::Day), ("b:music/two", Opener::Day)] {
        assert!(m.due(&id(key), rule), "{key} {rule:?}");
    }
    assert!(m.due(&id("b:music/two"), Opener::Once) && m.due(&id("c:map/m"), Opener::Day));
    assert!(
        mark(&mut st, &id("a:music/one"), Opener::Once, today) && mark(&mut st, &id("c:map/m"), Opener::Day, today)
    );
    let m = Marks::read(&st, today, BTreeSet::new());
    assert!(!m.due(&id("a:music/one"), Opener::Once) && !m.due(&id("c:map/m"), Opener::Day));
}

#[test]
fn a_mark_past_the_caps_is_refused() {
    let today = day("2026-12-12");
    let mut st = ModState::default();
    for i in 0..MAX_ENTRIES {
        assert!(st.set(&id(&format!("f:music/s{i}")), "on", StateValue::Bool(false)));
    }
    assert!(!mark(&mut st, &id("g:music/new"), Opener::Once, today));
    assert!(mark(&mut st, &id("f:music/s0"), Opener::Day, today), "an entry that is there takes the field");
    let text = st.write();
    assert!(text.len() as u64 <= MAX_FILE_BYTES, "{} bytes", text.len());
    let m = Marks::read(&ModState::parse(text.as_bytes()).unwrap(), today, BTreeSet::new());
    assert!(!m.due(&id("f:music/s0"), Opener::Day));
    let mut full = ModState::default();
    let key = id("h:map/m");
    for i in 0..MAX_FIELDS {
        assert!(full.set(&key, &format!("f{i}"), StateValue::Int(1)));
    }
    assert!(!mark(&mut full, &key, Opener::Once, today));
}

#[test]
fn the_opener_field_is_checked() {
    let one = |t: &str| parse_toml(t.as_bytes(), None);
    for rule in Opener::ALL {
        let def = one(&format!("type = \"song\"\nfile = \"a.ogg\"\nopener = \"{}\"\n", rule.name())).unwrap();
        assert!(matches!(def, MusicDef::Song(s) if s.opener == Some(rule)));
    }
    let list = one("type = \"playlist\"\n[[song]]\nfile = \"a.ogg\"\n[[song]]\nfile = \"b.ogg\"\nopener = \"day\"\n");
    match list.unwrap() {
        MusicDef::Playlist { songs, .. } => assert_eq!([songs[0].opener, songs[1].opener], [None, Some(Opener::Day)]),
        other => panic!("{other:?}"),
    }
    let e = one("type = \"song\"\nfile = \"a.ogg\"\nopener = \"always\"\n").unwrap_err();
    assert!(e[0].2.contains("\"once\", \"session\" or \"day\""), "{e:?}");
    let e = one("type = \"song\"\nfile = \"a.ogg\"\nloop = [0.0, 4.0]\nopener = \"once\"\n").unwrap_err();
    assert!(e[0].2.contains("loop"), "{e:?}");
    let e = one("type = \"song\"\nfile = \"a.ogg\"\nopener = 1\n").unwrap_err();
    assert!(!e.is_empty());
    let licensed = id("ssx:music/licensed/145");
    let e = parse_toml(b"type = \"song\"\nfile = \"a.ogg\"\nopener = \"once\"\n", Some(&licensed)).unwrap_err();
    assert!(e[0].2.contains("only a song the package adds"), "{e:?}");
}
