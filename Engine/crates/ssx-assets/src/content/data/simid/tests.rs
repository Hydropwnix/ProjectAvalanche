use super::*;
use crate::career::switches::{RuleSwitches, RuleValue, SessionRules};

fn session() -> SessionId {
    let rows = vec![SimRow {
        id: "file:data/xenon/gameexplorer/alps0101/x".into(),
        class: "simulation".into(),
        hash: ContentHash::of(b"x"),
        layer: "disc".into(),
    }];
    SessionId { id: SimContentId::of(&rows).expect("one row"), rows }
}

fn rules(pairs: &[(&str, RuleValue)]) -> SessionRules {
    let mut r = SessionRules::OFF;
    for (name, v) in pairs {
        r.set(name, *v, "pkg").expect("a value the switch takes");
    }
    r
}

#[test]
fn a_rule_row_hashes_its_value_and_a_flags_stays() {
    let base = session();
    assert_eq!(with_rules(session(), &SessionRules::OFF).map(|s| s.id).ok(), Some(base.id));
    let flags = rules(&[("gear.neverWears", RuleValue::Bool(true)), ("rewinds.unlimited", RuleValue::Bool(true))]);
    let made = with_rules(session(), &flags).expect("an id");
    let mut want = base.rows.clone();
    for name in ["gear.neverWears", "rewinds.unlimited"] {
        let hash = ContentHash::of(format!("{name}=true").as_bytes());
        want.push(SimRow { id: format!("rule:{name}"), class: "rule".into(), hash, layer: made.rows[1].layer.clone() });
    }
    assert_eq!((made.id, &made.rows), (SimContentId::of(&want).expect("rows"), &want));
    let id = |pairs: &[(&str, RuleValue)]| with_rules(session(), &rules(pairs)).expect("an id");
    let (h60, h600) = (id(&[("rewinds.history", RuleValue::Int(60))]), id(&[("rewinds.history", RuleValue::Int(600))]));
    assert_eq!(
        h60.rows.last().map(|r| (r.id.as_str(), r.hash)),
        Some(("rule:rewinds.history", ContentHash::of(b"rewinds.history=60")))
    );
    assert_ne!(h60.id, h600.id);
    let (s2, s40) =
        (id(&[("rewinds.heldSpeed", RuleValue::Number(2.5))]), id(&[("rewinds.heldSpeed", RuleValue::Int(40))]));
    assert_eq!(s2.rows.last().map(|r| r.hash), Some(ContentHash::of(b"rewinds.heldSpeed=2.5")));
    assert_ne!(s2.id, s40.id);
    assert!([h60.id, h600.id, s2.id, s40.id].iter().all(|i| *i != base.id && *i != made.id));
    let game = rules(&[("rewinds.history", RuleValue::Int(15)), ("rewinds.heldSpeed", RuleValue::Int(1))]);
    assert_eq!((game.switches, with_rules(session(), &game).map(|s| s.id).ok()), (RuleSwitches::OFF, Some(base.id)));
}

#[test]
fn a_refused_history_leaves_the_id_and_the_held_speed_stays() {
    use crate::career::switches::reserve_history;
    use std::cell::Cell;
    let asked = rules(&[("rewinds.history", RuleValue::Int(600)), ("rewinds.heldSpeed", RuleValue::Number(2.5))]);
    let calls = Cell::new(Vec::new());
    let reserve = |n: usize| {
        calls.set([calls.take(), vec![n]].concat());
        Vec::<u8>::new().try_reserve(usize::MAX).map(|()| n)
    };
    let mut refused = asked.clone();
    assert!(reserve_history(&mut refused, reserve).is_err());
    assert_eq!(calls.take(), [18_000], "reserved once, for 600 s");
    assert_eq!((refused.switches.rewind_history_s, refused.by("rewinds.history")), (15, None));
    assert_eq!((refused.switches.rewind_held_speed.get(), refused.by("rewinds.heldSpeed")), (2.5, Some("pkg")));
    let id = with_rules(session(), &refused).expect("an id");
    let held_only = with_rules(session(), &rules(&[("rewinds.heldSpeed", RuleValue::Number(2.5))])).expect("an id");
    assert_eq!((id.id, &id.rows), (held_only.id, &held_only.rows));
    assert!(id.rows.iter().all(|r| r.id != "rule:rewinds.history"));
    assert_ne!(id.id, with_rules(session(), &asked).expect("an id").id);
    let mut kept = asked.clone();
    assert_eq!(reserve_history(&mut kept, Ok::<_, ()>), Ok(Some(18_000)));
    assert_eq!(kept, asked);
    let mut game = rules(&[("rewinds.heldSpeed", RuleValue::Number(2.5))]);
    assert_eq!(reserve_history(&mut game, |_| -> Result<usize, ()> { unreachable!("nothing to reserve") }), Ok(None));
}

fn field(name: &str, class: Class) -> ssx_content::data::vault::FieldSpec {
    ssx_content::data::vault::FieldSpec {
        key: ssx_formats::attrib::fnv1(name.as_bytes()),
        name: name.into(),
        type_hash: 0,
        kind: ssx_formats::attrib::value::ValueKind::Raw,
        array: false,
        ty: ssx_content::data::schema::FieldType::Scalar(ssx_content::data::schema::Scalar::IntOf(vec![0, 1])),
        class,
        source: String::new(),
        note: String::new(),
    }
}

fn file_rows() -> Vec<SimRow> {
    ["big/data0/rules.bin", "big/cache0/alps0101.col"]
        .iter()
        .map(|p| SimRow {
            id: file_id(p),
            class: "file".into(),
            hash: ContentHash::of(p.as_bytes()),
            layer: "ssx".into(),
        })
        .collect()
}

#[test]
fn a_disc_events_rows_are_unchanged() {
    for name in ["exp_alps_grandgolliat_drop_1_trick", "chapter_1_alps_race", "test_plane_drop_1"] {
        assert!(drop_name_ok(name), "{name}");
        assert_eq!(added_event(name), None, "{name}");
    }
    assert!(!drop_name_ok("ssx:exp_alps_grandgolliat_drop_1_trick"));
    assert!(!drop_name_ok("a(b)"));
    assert!(drop_name_ok("evtest:alps_trick"));
}

#[test]
fn an_added_event_never_has_a_disc_events_id() {
    let fields = vec![field("UI_DropType", Class::Simulation), field("UI_DropName", Class::Presentation)];
    let drop: toml::Table = "UI_DropType = 0\nUI_DropName = \"x\"".parse().unwrap();
    let event: toml::Table = "UI_DropType = 0\nrivals = [[1, 2]]".parse().unwrap();
    let layer = |id: &ContentId| format!("{} (package)", id.namespace());
    let disc = SimContentId::of(&file_rows()).unwrap();
    let rows = |ns: &str| {
        let id = ContentId::new(ns, Kind::Event, "alps_trick").unwrap();
        let mut rows = file_rows();
        rows.extend(added_event_rows(&id, (&drop, &event), (&fields, &fields), &layer).unwrap());
        rows
    };
    let (a, b) = (rows("pkg-a"), rows("pkg-b"));
    assert_eq!(a.len(), file_rows().len() + 2);
    assert!(a.iter().any(|r| r.id == "pkg-a:event/alps_trick" && r.class == "simulation"));
    let (ia, ib) = (SimContentId::of(&a).unwrap(), SimContentId::of(&b).unwrap());
    assert_ne!(ia, disc);
    assert_ne!(ia, ib);
    let mut changed = drop.clone();
    changed.insert("UI_DropName".into(), toml::Value::String("y".into()));
    let id = ContentId::new("pkg-a", Kind::Event, "alps_trick").unwrap();
    let mut c = file_rows();
    c.extend(added_event_rows(&id, (&changed, &event), (&fields, &fields), &layer).unwrap());
    assert_eq!(SimContentId::of(&c).unwrap(), ia);
    let mut riv = event.clone();
    riv.insert("rivals".into(), "x = [[1, 3]]".parse::<toml::Table>().unwrap()["x"].clone());
    let mut c = file_rows();
    c.extend(added_event_rows(&id, (&drop, &riv), (&fields, &fields), &layer).unwrap());
    assert_ne!(SimContentId::of(&c).unwrap(), ia);
}

#[test]
fn an_added_events_start_and_lighting_are_simulation_and_its_seams_view() {
    let fields = vec![field("UI_DropType", Class::Simulation)];
    let drop: toml::Table = "UI_DropType = 0".parse().unwrap();
    let event: toml::Table = "UI_DropType = 0\nlighting = \"ssx:lighting/rockies_day_lighting\"\nseams = false\n\
        [start]\nposition = [0.0, 1.0, 0.0]\nheading = [0.0, 0.0, 1.0]"
        .parse()
        .unwrap();
    let layer = |id: &ContentId| format!("{} (package)", id.namespace());
    let id = ContentId::new("pkg-a", Kind::Event, "test_scene").unwrap();
    let rows_of = |event: &toml::Table| {
        let mut rows = file_rows();
        rows.extend(added_event_rows(&id, (&drop, event), (&fields, &fields), &layer).unwrap());
        rows
    };
    let of = |event: &toml::Table| SimContentId::of(&rows_of(event)).unwrap();
    let sim_row = |event: &toml::Table| {
        rows_of(event).into_iter().find(|r| r.id == "pkg-a:event/test_scene" && r.class == "simulation").unwrap().hash
    };
    let base = of(&event);
    let with = |key: &str, text: &str| {
        let mut e = event.clone();
        e.insert(key.into(), format!("x = {text}").parse::<toml::Table>().unwrap()["x"].clone());
        of(&e)
    };
    assert_ne!(with("start", "{ position = [0.0, 1.5, 0.0], heading = [0.0, 0.0, 1.0] }"), base);
    assert_ne!(with("start", "{ position = [0.0, 1.0, 0.0], heading = [1.0, 0.0, 0.0] }"), base);
    assert_ne!(with("lighting", "\"ssx:lighting/default_lighting\""), base);
    assert!(!rows_of(&event).iter().any(|r| r.class == "view"));
    let mut without = event.clone();
    without.remove("seams");
    assert_eq!(of(&without), base);
    let mut closed = event.clone();
    closed.insert("seams".into(), toml::Value::Boolean(true));
    assert_eq!(sim_row(&closed), sim_row(&event));
    assert!(rows_of(&closed).iter().any(|r| r.id == "pkg-a:event/test_scene" && r.class == "view"));
    assert_ne!(of(&closed), base);
}
