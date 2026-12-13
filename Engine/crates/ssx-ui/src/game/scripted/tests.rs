use super::*;
use crate::game::store::DataDefinition;

fn s(v: &str) -> BridgeValue {
    BridgeValue::String(v.into())
}

fn store(on: bool) -> DataStore {
    let mut st = DataStore::default();
    let def = DataDefinition {
        actions: vec![("m:buy".into(), "m:buy".into())],
        data: vec![
            ("m:items".into(), "items".into(), "array".into()),
            ("m:count".into(), "count".into(), "int".into()),
            ("m:title".into(), "title".into(), "string".into()),
            ("m:card".into(), "card".into(), "object".into()),
        ],
        bindings: vec![],
        data_actions: vec![("m:items".into(), "m:pick".into(), "m:pick".into())],
    };
    st.definitions.insert("m:store".into(), def);
    if on {
        st.active.push("m:store".into());
    }
    st
}

#[test]
fn a_registration_is_the_packages_own() {
    let mut p = ScriptProviders::default();
    assert!(p.register("m:store", "o").unwrap_err().contains("not a provider of o's"));
    assert!(p.register("store", "m").is_err(), "a bare name is the game's");
    p.register("m:store", "m").unwrap();
    p.publish(&store(true), "m:store", "count", BridgeValue::Number(2.0)).unwrap();
    assert!(p.action("m:store", "m:buy", BridgeValue::Nil, None).is_ok());
    p.forget("m:store");
    assert!(p.values.is_empty() && p.events.is_empty() && p.changed.is_empty());
    let refused = p.action("m:store", "m:buy", BridgeValue::Nil, None).unwrap_err();
    assert!(refused.contains("not served: its package's script has not registered"), "{refused}");
}

#[test]
fn a_publish_is_held_to_the_definition_and_the_caps() {
    let (mut p, st) = (ScriptProviders::default(), store(true));
    assert!(p.publish(&st, "m:store", "count", BridgeValue::Number(1.0)).unwrap_err().contains("not registered"));
    p.register("m:store", "m").unwrap();
    let mut publish = |dp: &str, v: BridgeValue| p.publish(&st, "m:store", dp, v);
    assert!(publish("count", BridgeValue::Number(1.0)).is_ok());
    assert!(publish("count", BridgeValue::Number(0.5)).is_err());
    assert!(publish("count", BridgeValue::Number(f64::from(i32::MAX) + 1.0)).is_err());
    assert!(publish("title", BridgeValue::Number(1.0)).is_err());
    assert!(publish("nosuch", BridgeValue::Nil).unwrap_err().contains("no data object nosuch"));
    assert!(publish("items", BridgeValue::List(vec![s("a")])).is_ok());
    assert!(publish("card", BridgeValue::List(vec![s("a")])).is_err(), "an object is no list");
    assert!(publish("card", BridgeValue::List(vec![])).is_ok(), "an empty table is an empty object");
    assert!(publish("title", s(&"x".repeat(caps::VALUE_BYTES))).is_err());
    let deep = (0..40).fold(BridgeValue::Nil, |v, _| BridgeValue::List(vec![v]));
    assert!(publish("items", deep).is_err(), "nested past the bridge's depth");
    let mut p = ScriptProviders::default();
    p.register("m:store", "m").unwrap();
    let chunk = || s(&"x".repeat(63 << 10));
    p.values.insert(("m:store".into(), "a".into()), BridgeValue::List((0..16).map(|_| chunk()).collect()));
    p.publish(&st, "m:store", "title", s("short")).unwrap();
    let over = p.publish(&st, "m:store", "title", chunk()).unwrap_err();
    assert!(over.contains("bytes of values held (at most 1048576)"), "{over}");
    assert!(p.changed.contains(&("m:store".into(), "title".into())));
}

#[test]
fn a_raise_is_the_packages_own_while_active() {
    let mut p = ScriptProviders::default();
    p.register("m:store", "m").unwrap();
    assert!(p.may_raise(&store(true), "m:store", "go_to_menu").unwrap_err().contains("own"));
    assert!(p.may_raise(&store(true), "m:store", "o:back").unwrap_err().contains("own"));
    assert!(p.may_raise(&store(false), "m:store", "m:back").unwrap_err().contains("not active"));
    assert!(p.may_raise(&store(true), "m:store", "m:back").is_ok());
}

#[test]
fn a_nav_action_finds_its_packages_provider() {
    assert_eq!(ScriptProviders::nav_provider(&store(true), "m:buy").as_deref(), Some("m:store"));
    assert_eq!(ScriptProviders::nav_provider(&store(true), "m:pick").as_deref(), Some("m:store"));
    assert_eq!(ScriptProviders::nav_provider(&store(true), "m:other"), None);
    assert_eq!(ScriptProviders::nav_provider(&store(false), "m:buy"), None, "not active");
    assert_eq!(ScriptProviders::nav_provider(&store(true), "o:buy"), None);
}

#[test]
fn the_events_are_capped_and_the_drops_counted() {
    let mut p = ScriptProviders::default();
    p.register("m:store", "m").unwrap();
    for _ in 0..caps::GAME_WAITING {
        assert_eq!(p.action("m:store", "m:buy", BridgeValue::Nil, None), Ok(None));
    }
    assert_eq!(p.action("m:store", "m:buy", BridgeValue::Nil, None), Ok(Some(1)));
    assert_eq!(p.action("m:store", "m:buy", BridgeValue::Nil, None), Ok(Some(2)));
    assert_eq!(p.action("m:store", "m:buy", BridgeValue::Nil, None), Ok(None));
    assert_eq!((p.events.len(), p.dropped), (caps::GAME_WAITING, 3));
}

#[test]
fn refusals_are_told_once_and_capped() {
    let mut p = ScriptProviders::default();
    assert!(p.told("m", "a".into()).is_some());
    assert!(p.told("m", "a".into()).is_none());
    for n in 1..TOLD {
        assert!(p.told("m", format!("l{n}")).is_some());
    }
    assert_eq!(p.told("m", "more".into()).as_deref(), Some("content: more refusals of m's providers are counted"));
    assert!(p.told("m", "again".into()).is_none());
    assert!(p.told("o", "a".into()).is_none(), "the line was told");
    assert!(p.told("o", "b".into()).is_some());
}
