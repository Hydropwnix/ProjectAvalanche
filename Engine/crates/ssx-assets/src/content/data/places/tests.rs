use ssx_content::data::schema::{Class, FieldType, Scalar};
use ssx_content::data::vault::FieldSpec;
use ssx_content::{ContentId, Kind};
use ssx_formats::attrib::value::ValueKind;

use super::added::{added_key, added_name, drop_of};
use super::rules;

fn spec(key: u32, name: &str, kind: ValueKind, ty: FieldType) -> FieldSpec {
    FieldSpec {
        key,
        name: name.into(),
        type_hash: 0,
        kind,
        array: false,
        ty,
        class: Class::Presentation,
        source: String::new(),
        note: String::new(),
    }
}

fn text(one_of: &[&str]) -> FieldType {
    FieldType::Scalar(Scalar::Text { max: 64, one_of: one_of.iter().map(|s| s.to_string()).collect() })
}

fn range_fields() -> Vec<FieldSpec> {
    let f = FieldType::Scalar(Scalar::Float { min: -720.0, max: 720.0, f32: true });
    vec![
        spec(rules::F_GLOBE, "0x49635fff", ValueKind::ClassRefSpec(0xAAEF_B344), text(&["globe/Earth"])),
        spec(rules::F_LONLAT, "0x5a70806e", ValueKind::Vector2, FieldType::Tuple(vec![f.clone(), f])),
    ]
}

fn table(s: &str) -> toml::Table {
    s.parse().unwrap()
}

#[test]
fn an_added_record_is_named_by_its_namespace_and_path() {
    let a: ContentId = "pkg-a:event/test/one".parse().unwrap();
    let b: ContentId = "pkg-b:event/test/one".parse().unwrap();
    assert_eq!(added_name(&a), "pkg-a:test/one");
    assert_ne!(added_key(&a), added_key(&b));
    assert_eq!(added_key(&a), ssx_formats::attrib::fnv1(b"pkg-a:test/one"));
    assert_eq!(drop_of(&a).to_string(), "pkg-a:drop/test/one");
    assert_eq!(crate::content::data::events::event_id(&added_name(&a)), Some(a));
}

#[test]
fn a_range_needs_the_globe_and_a_place_on_it() {
    let f = range_fields();
    assert!(
        rules::range(
            &table(
                r#""0x49635fff" = "globe/Earth"
"0x5a70806e" = [138.0, 35.0]"#
            ),
            &f
        )
        .is_empty()
    );
    let no_globe = rules::range(
        &table(
            r#""0x49635fff" = ""
"0x5a70806e" = [0.0, 0.0]"#,
        ),
        &f,
    );
    assert_eq!(no_globe.len(), 1);
    assert_eq!(no_globe[0].0, "0x49635fff");
    for place in ["[181.0, 0.0]", "[-181.0, 0.0]", "[0.0, 90.5]", "[0.0, -91.0]"] {
        let t = table(&format!("\"0x49635fff\" = \"globe/Earth\"\n\"0x5a70806e\" = {place}"));
        assert_eq!(rules::range(&t, &f).len(), 1, "{place}");
    }
}

#[test]
fn an_added_drop_is_one_the_sign_in_opens_on_a_peak() {
    let int = FieldType::Scalar(Scalar::IntOf(vec![0, 1, 2, 3, 4_294_967_295]));
    let f = vec![
        spec(rules::F_DROP_TYPE, "0x555eebd2", ValueKind::Raw, int),
        spec(rules::F_GE_DROP, "0xb9c2cfc5", ValueKind::ClassRefSpec(0x21D3_2837), text(&["ge_drop/a"])),
        spec(rules::F_DROP_PEAK, "0x8296da5a", ValueKind::ClassRefSpec(0x56F1_7E20), text(&["peak/p"])),
    ];
    let peak_ok = |s: &str| s == "peak/p";
    let rec = |ty: i64, ge: &str, peak: &str| {
        table(&format!("\"0x555eebd2\" = {ty}\n\"0xb9c2cfc5\" = \"{ge}\"\n\"0x8296da5a\" = \"{peak}\""))
    };
    assert_eq!(rules::ADDED_DROP_TYPE, rules::EXPLORE_DROP_TYPE);
    assert!(rules::drop(&rec(0, "ge_drop/a", "peak/p"), &f, &peak_ok).is_empty());
    assert_eq!(rules::drop_type(&rec(0, "ge_drop/a", "peak/p"), &f), None);
    for ty in [1, 2, 3, 4_294_967_295] {
        let (field, why) = rules::drop_type(&rec(ty, "ge_drop/a", "peak/p"), &f).expect("refused");
        assert_eq!(field, "0x555eebd2");
        assert!(why.starts_with(&format!("{ty}: an added event is an Explore drop (0)")), "{why}");
    }
    let (_, why) = rules::drop_type(&rec(2, "ge_drop/a", "peak/p"), &f).unwrap();
    assert!(why.contains("a type 2 is listed only in the free ride's game mode"), "{why}");
    assert_eq!(rules::drop(&rec(0, "", "peak/p"), &f, &peak_ok).len(), 1);
    assert_eq!(rules::drop(&rec(0, "ge_drop/a", ""), &f, &peak_ok).len(), 1);
}

#[test]
fn the_added_schema_requires_the_layout_and_names_the_added_records() {
    let f = range_fields();
    let widen = |s: &FieldSpec| if s.key == rules::F_GLOBE { vec!["pkg:range/x".to_string()] } else { Vec::new() };
    let rs = rules::schema("range (added)", &f, &[rules::F_GLOBE], &[rules::F_LONLAT], &widen);
    assert!(!rs.fields["0x49635fff"].optional);
    assert!(!rs.fields["0x5a70806e"].optional);
    let FieldType::Scalar(Scalar::Text { one_of, .. }) = &rs.fields["0x49635fff"].ty else { panic!("a text") };
    assert_eq!(one_of, &["globe/Earth".to_string(), "pkg:range/x".to_string()]);
    let rs = rules::schema("range (added)", &f, &[], &[], &|_| Vec::new());
    assert!(rs.fields.values().all(|f| f.optional));
    assert_eq!(Kind::parse("peak"), Some(Kind::Peak));
}

#[test]
fn a_peak_picture_is_the_discs_or_its_own_packages() {
    use rules::Picture;
    let peak: ContentId = "evtest:peak/testpeak".parse().unwrap();
    let disc: std::collections::BTreeSet<String> = ["assets/peak/alps_1.dds".to_string()].into();
    assert_eq!(rules::picture("assets/peak/alps_1.dds", &peak, &disc), Picture::Disc);
    assert_eq!(
        rules::picture("evtest:texture/peaks/testpeak", &peak, &disc),
        Picture::Package("evtest:texture/peaks/testpeak".parse().unwrap())
    );
    for refused in ["other:texture/peaks/x", "ssx:texture/fe/assets/peak/alps_1", "evtest:peak/x", "", "../x.dds"] {
        assert!(matches!(rules::picture(refused, &peak, &disc), Picture::Refused(_)), "{refused}");
    }
    let fallback = rules::PICTURE_FALLBACK;
    assert!(fallback.starts_with("assets/") && fallback.ends_with(".dds"));
}

#[test]
fn an_added_drop_point_lies_among_the_drop_screens_points() {
    use ssx_content::data::schema::{FieldSchema, RecordSchema};
    let (ty, source) = rules::drop_point_type(202.7, 983.1);
    let FieldType::Tuple(v) = &ty else { panic!("a pair") };
    assert_eq!(v.len(), 2);
    let FieldType::Scalar(Scalar::Float { min, max, .. }) = v[0] else { panic!("floats") };
    assert!((min - 202.7 / 4.0).abs() < 1e-3 && (max - 983.1 * 4.0).abs() < 1e-2, "{min} {max}");
    assert!(source.contains("droppos.rnf"));
    let mut rs = RecordSchema::new("drop (added ui_drop)");
    let field = FieldSchema { ty, class: Class::Presentation, source, note: String::new(), optional: false };
    rs.fields.insert("0x5a0bdb1e".into(), field);
    let check = |s: &str| {
        let t = table(&format!("\"0x5a0bdb1e\" = {s}"));
        ssx_content::data::check_table(&rs, &t, &Default::default(), ssx_content::data::Mode::Whole).len()
    };
    assert_eq!(check("[711.958, 247.0947]"), 0);
    assert_eq!(check("[0.0, 0.0]"), 2);
    assert_eq!(check("[711.958, 4000.0]"), 1);
}

#[test]
fn an_added_events_title_is_a_string_of_its_package_with_an_english_text() {
    use std::collections::BTreeMap;
    let race: ContentId = "evtitle:string/race".parse().unwrap();
    let long: ContentId = "evtitle:string/long".parse().unwrap();
    let mut facts = BTreeMap::new();
    facts.insert(race.clone(), Ok(()));
    facts.insert(
        long.clone(),
        Err("its English text (strings/en.toml, line 2): a title is at most 64 characters".into()),
    );
    let event = |title: &str| table(&format!("title = \"{title}\""));
    let title = |t: &toml::Table, on_map: bool| rules::title(t, "evtitle", on_map, &facts);
    assert_eq!(title(&event("evtitle:string/race"), true), Ok(Some(race.clone())));
    assert_eq!(title(&event("evtitle:string/race"), false), Ok(Some(race)));
    assert_eq!(title(&toml::Table::new(), false), Ok(None));
    let (path, why) = title(&toml::Table::new(), true).unwrap_err();
    assert_eq!(path, "");
    assert!(why.contains("names its title (`title = \"evtitle:string/<key>\"`"), "{why}");
    for (value, want) in [
        ("other:string/race", "other:string/race is not this package's string (`evtitle:string/<key>`)"),
        ("ssx:string/txt_nm_drp_alps_1_1", "is not this package's string"),
        ("ava:string/txt_ava_hub_title", "is not this package's string"),
        ("evtitle:event/race", "a string id of the package"),
        ("TXT_NM_DRP_ALPS_1_1", "a string id of the package"),
        ("evtitle:string/missing", "no English text of it (strings/en.toml: `missing = \"…\"`)"),
        ("evtitle:string/long", "evtitle:string/long: its English text (strings/en.toml, line 2): a title is at most"),
    ] {
        let (path, why) = title(&event(value), false).unwrap_err();
        assert_eq!(path, rules::TITLE, "{value}");
        assert!(why.contains(want), "{value}: {why}");
    }
    let (_, why) = title(&table("title = 7"), false).unwrap_err();
    assert!(why.contains("a string id"), "{why}");
}

#[test]
fn a_title_is_an_added_events_field_alone() {
    use ssx_content::data::{Mode, check_table, schema::RecordSchema};
    let mut added = RecordSchema::new("event (added ui_drop)");
    added.fields.insert(rules::TITLE.into(), rules::title_field());
    let check = |rs: &RecordSchema, s: &str, mode: Mode| -> Vec<String> {
        check_table(rs, &table(s), &Default::default(), mode).into_iter().map(|p| p.message).collect()
    };
    assert!(check(&added, "title = \"evtitle:string/race\"", Mode::Whole).is_empty());
    assert!(check(&added, "", Mode::Whole).is_empty());
    let wrong = check(&added, "title = \"evtitle:event/race\"", Mode::Whole);
    assert!(wrong.iter().any(|m| m.contains("evtitle:event/race is not a string id")), "{wrong:?}");
    let wrong = check(&added, "title = \"Race\"", Mode::Whole);
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(rules::title_field().class == Class::Presentation);
    let disc = rules::schema("event exp_alps_1_1", &range_fields(), &[], &[], &|_| Vec::new());
    for mode in [Mode::Whole, Mode::Patch] {
        let found = check(&disc, "title = \"evtitle:string/race\"", mode);
        assert!(found.iter().any(|m| m.contains("\"title\" is no field of event exp_alps_1_1")), "{found:?}");
    }
}

#[test]
fn an_added_range_is_opened_by_an_explore_drop_on_its_peaks() {
    use std::collections::BTreeMap;
    let (north, south, east) = (1, 2, 3);
    let peaks = BTreeMap::from([(10, north), (20, south), (30, east)]);
    let drops = [(rules::EXPLORE_DROP_TYPE, 10), (1, 20), (0, 99)];
    assert_eq!(rules::unopened_ranges(&[north, south, east], &peaks, &drops), [south, east]);
    assert_eq!(rules::unopened_ranges(&[north], &peaks, &[]), [north]);
}
