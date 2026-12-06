use super::*;

fn field(name: &str, kind: ValueKind, layout: Layout, array: bool) -> StoreField {
    StoreField { key: 0x1000 + name.len() as u32, name: name.into(), type_hash: 7, kind, layout, array }
}

fn no_refs(_: &RefSpec) -> String {
    String::new()
}

fn refs(class: u32, s: &str) -> Option<RefSpec> {
    (s == "equipment/0x00000001").then_some(RefSpec { class, collection: 1 })
}

#[test]
fn every_layout_round_trips() {
    let cases = [
        (field("a", ValueKind::Int8, Layout::Int, false), Value::Int8(-3)),
        (field("bb", ValueKind::UInt32, Layout::Int, false), Value::UInt32(4_000_000_000)),
        (field("ccc", ValueKind::Float, Layout::Float, false), Value::Float(1.12)),
        (field("dddd", ValueKind::Raw, Layout::Enum, false), Value::Raw { bytes: vec![0xFF; 4], pointers: vec![] }),
        (
            field("eeeee", ValueKind::Raw, Layout::MinMax, false),
            Value::Raw { bytes: vec![0, 0, 0, 0x23, 0, 0, 0, 0x32], pointers: vec![] },
        ),
        (
            field("ffffff", ValueKind::Raw, Layout::Slots, false),
            Value::Raw { bytes: vec![1, 1, 1, 2, 0], pointers: vec![] },
        ),
    ];
    for (f, v) in cases {
        let t = to_toml(&f, &v, &no_refs).unwrap();
        assert_eq!(from_toml(&f, &t, &refs).unwrap(), v, "{}", f.name);
    }
    let r = field("g", ValueKind::ClassRefSpec(5), Layout::Ref, false);
    let v = from_toml(&r, &Toml::String("equipment/0x00000001".into()), &refs).unwrap();
    assert_eq!(v, Value::Ref(RefSpec { class: 5, collection: 1 }));
    let f = field("dddd", ValueKind::Raw, Layout::Enum, false);
    let t = to_toml(&f, &Value::Raw { bytes: vec![0xFF; 4], pointers: vec![] }, &no_refs).unwrap();
    assert_eq!(t, Toml::Integer(-1));
}

#[test]
fn values_outside_the_layout_are_refused() {
    let i8f = field("a", ValueKind::Int8, Layout::Int, false);
    assert!(from_toml(&i8f, &Toml::Integer(200), &refs).unwrap_err().contains("does not fit"));
    let ff = field("ccc", ValueKind::Float, Layout::Float, false);
    assert!(from_toml(&ff, &Toml::Float(f64::NAN), &refs).is_err());
    assert!(from_toml(&ff, &Toml::Float(1e300), &refs).is_err());
    let mm = field("eeeee", ValueKind::Raw, Layout::MinMax, false);
    assert!(from_toml(&mm, &Toml::Array(vec![Toml::Integer(1)]), &refs).is_err());
    let r = field("g", ValueKind::ClassRefSpec(5), Layout::Ref, false);
    assert!(from_toml(&r, &Toml::String("equipment/nope".into()), &refs).unwrap_err().contains("names no collection"));
    let mut own = Vec::new();
    let mut t = toml::Table::new();
    t.insert("zzz".into(), Toml::Integer(1));
    assert!(apply(std::slice::from_ref(&i8f), &mut own, &t, &refs).unwrap_err().contains("no field"));
    assert!(own.is_empty());
}

#[test]
fn apply_writes_own_fields() {
    let list = field("list", ValueKind::Int32, Layout::Int, true);
    let one = field("one", ValueKind::UInt8, Layout::Int, false);
    let mut own = vec![Field {
        key: one.key,
        type_hash: 7,
        source: FieldSource::Inline,
        data: FieldData::Single(Value::UInt8(1)),
    }];
    let t: toml::Table = toml::from_str("one = 9\nlist = [1, 2, 3]").unwrap();
    apply(&[list.clone(), one.clone()], &mut own, &t, &refs).unwrap();
    assert_eq!(own.len(), 2);
    assert_eq!(own[0].data, FieldData::Single(Value::UInt8(9)));
    assert_eq!(own[1].data, FieldData::Array(vec![Value::Int32(1), Value::Int32(2), Value::Int32(3)]));
}
