use std::sync::Arc;

use super::*;

fn s(v: &str) -> NetValue {
    NetValue::String(v.as_bytes().to_vec())
}

fn catalog() -> Catalog {
    let id = ssx_content::ContentId::parse("m:ui/viewmodels/datadefinitions/store").unwrap();
    let dd = br#"{"actions": [{"viewname": "m:buy", "actionname": "m:buy"}],
        "data": [{"viewname": "m:items", "type": "array", "dpname": "items"},
            {"viewname": "m:count", "type": "int", "dpname": "count"},
            {"viewname": "m:title", "type": "string", "dpname": "title"},
            {"viewname": "m:card", "type": "object", "dpname": "card"}]}"#;
    let (name, d) = ssx_content::ui::flow::script::read(&id, dd, "m").unwrap();
    let mut c = Catalog::default();
    c.providers.insert(name, Arc::new(d));
    c
}

#[test]
fn a_registration_needs_the_packages_own_definition() {
    let (c, mut st, mut o) = (catalog(), ProviderState::default(), Vec::new());
    assert!(st.register("m", "nosuch", Handlers::default(), &c, &mut o).unwrap_err().contains("no data definition"));
    assert!(st.register("o", "store", Handlers::default(), &c, &mut o).unwrap_err().contains("o:ui/viewmodels"));
    assert!(st.register("m", "m:store", Handlers::default(), &c, &mut o).unwrap_err().contains("[A-Za-z0-9_]"));
    st.register("m", "store", Handlers::default(), &c, &mut o).unwrap();
    assert!(st.register("m", "store", Handlers::default(), &c, &mut o).unwrap_err().contains("registered already"));
    assert_eq!(o, [ProviderOrder::Register { provider: "m:store".into(), package: "m".into() }]);
    st.forget("m");
    assert_eq!(st.ended, ["m:store"]);
    assert!(st.publish("m", ("store", "count"), NetValue::Number(1.0), &c, &mut o).is_err(), "ended");
}

#[test]
fn a_publish_is_held_to_its_type_and_caps() {
    let (c, mut st, mut o) = (catalog(), ProviderState::default(), Vec::new());
    st.register("m", "store", Handlers::default(), &c, &mut o).unwrap();
    let mut p = |dp: &str, v: NetValue| st.publish("m", ("store", dp), v, &c, &mut o);
    assert!(p("count", NetValue::Number(3.0)).is_ok());
    assert!(p("count", NetValue::Number(3.5)).unwrap_err().contains("whole number"));
    assert!(p("count", s("3")).unwrap_err().contains("a string"));
    assert!(p("title", NetValue::String(vec![0xff])).unwrap_err().contains("not UTF-8"));
    assert!(p("nosuch", NetValue::Nil).unwrap_err().contains("no data object nosuch"));
    let list = NetValue::Table(vec![(NetValue::Number(1.0), s("a")), (NetValue::Number(2.0), s("b"))]);
    assert!(p("items", list.clone()).is_ok());
    assert!(p("card", list).unwrap_err().contains("a list"));
    let mixed = NetValue::Table(vec![(NetValue::Number(1.0), s("a")), (s("k"), s("b"))]);
    assert!(p("card", mixed).unwrap_err().contains("neither 1 … n nor strings"));
    assert!(p("card", NetValue::Table(vec![])).is_ok(), "an empty table is an empty object");
    let wide = NetValue::Table((1..=4097).map(|i| (NetValue::Number(f64::from(i)), NetValue::Bool(true))).collect());
    assert!(p("items", wide).unwrap_err().contains("4096 table entries"));
    let big = s(&"x".repeat(caps::VALUE_BYTES));
    assert!(p("title", big).unwrap_err().contains("bytes (at most 65536)"));
    let mut st = ProviderState::default();
    st.register("m", "store", Handlers::default(), &c, &mut o).unwrap();
    for _ in 0..caps::CALLS_PER_FRAME {
        st.publish("m", ("store", "count"), NetValue::Number(1.0), &c, &mut o).unwrap();
    }
    let over = st.publish("m", ("store", "count"), NetValue::Number(1.0), &c, &mut o).unwrap_err();
    assert!(over.contains("64 publishes and raises a frame"), "{over}");
    st.calls.clear();
    assert!(st.publish("m", ("store", "count"), NetValue::Number(1.0), &c, &mut o).is_ok(), "the next frame");
}

#[test]
fn the_values_held_are_capped_per_package() {
    let (c, mut st, mut o) = (catalog(), ProviderState::default(), Vec::new());
    st.register("m", "store", Handlers::default(), &c, &mut o).unwrap();
    let chunk = || s(&"x".repeat(60 << 10));
    st.held.insert(("m:store".into(), "a".into()), caps::HELD_BYTES - (100 << 10));
    assert!(st.publish("m", ("store", "title"), chunk(), &c, &mut o).is_ok());
    assert!(st.publish("m", ("store", "title"), chunk(), &c, &mut o).is_ok(), "replaces its own value");
    let more = st.publish("m", ("store", "items"), NetValue::Table(vec![(NetValue::Number(1.0), chunk())]), &c, &mut o);
    assert!(more.unwrap_err().contains("bytes of values held (at most 1048576)"));
}

#[test]
fn a_raise_is_the_packages_own_event_while_active() {
    let (c, mut st, mut o) = (catalog(), ProviderState::default(), Vec::new());
    st.register("m", "store", Handlers::default(), &c, &mut o).unwrap();
    let active: BTreeSet<String> = ["m:store".to_string()].into();
    assert!(st.raise("m", ("store", "go_to_menu"), &active, &mut o).unwrap_err().contains("package's own"));
    assert!(st.raise("m", ("store", "o:back"), &active, &mut o).unwrap_err().contains("package's own"));
    assert!(st.raise("m", ("store", "m:back"), &BTreeSet::new(), &mut o).unwrap_err().contains("not active"));
    st.raise("m", ("store", "m:back"), &active, &mut o).unwrap();
    assert_eq!(o.last(), Some(&ProviderOrder::Raise { provider: "m:store".into(), event: "m:back".into() }));
}
