use super::super::probe::{paths, refused_outside};
use super::*;
use crate::recipe::parse;

const TARGET: &str = "ssx:texture/fe/assets/equipmenticons/moby_top_15";

const RIDER: &str = r#"
rider = "ssx:character/elise"
suit = "ssx:gear/suit"
board = "ssx:board/board"
gear = ["ssx:gear/goggles"]
anim = "ssx:anim/idle"
hold = 0.5
lighting = "ssx:lighting/default_lighting"
width = 84
height = 48
[camera]
yaw = 20.0
pitch = 5.0
distance = 3.0
target = [0.0, 1.0, 0.0]
"#;

const OTHERS: [&str; 4] = [
    "item = \"ssx:board/board\"\nrider = \"ssx:character/elise\"\nwidth = 1\nheight = 1024\n",
    "model = \"ssx:model/rock\"\nmaterial = \"ssx:material/rock\"\nwidth = 64\nheight = 64\n",
    "object = \"ssx:object/rock\"\nwidth = 64\nheight = 64\n",
    "wearer = \"ssx:character/elise\"\nwidth = 84\nheight = 48\n",
];

fn reads(text: &str) -> bool {
    toml::from_str::<toml::Table>(text).is_ok_and(|t| parse(TARGET, &t).is_ok())
}

#[test]
fn the_recipe_schema_is_its_readers() {
    let rs = render_recipe();
    let names: Vec<&str> = rs.fields.keys().map(String::as_str).collect();
    let mut keys = KEYS.to_vec();
    keys.sort_unstable();
    assert_eq!(names, keys, "the schema's fields are the reader's keys (a map in key order)");
    for (path, x) in rs.flat() {
        assert!(!matches!(x.ty, FieldType::Scalar(Scalar::Fixed(_))), "{path} has no type");
        assert_eq!(x.class, Class::View, "{path}");
    }
    for (key, kinds) in ID_KEYS {
        assert_eq!(rs.fields[key].ty, ids(kinds), "{key}");
    }
    let mut given = Vec::new();
    for sample in std::iter::once(RIDER).chain(OTHERS) {
        given.extend(refused_outside(&rs, sample, &[], &reads).unwrap_or_else(|e| panic!("{e}\n{sample}")));
    }
    for p in paths(&rs) {
        assert!(given.contains(&p), "{p} is in no sample the reader takes");
    }
}

#[test]
fn the_sides_are_required() {
    let rs = render_recipe();
    assert!(!rs.fields["width"].optional && !rs.fields["height"].optional);
    assert!(!reads("wearer = \"ssx:character/elise\"\nwidth = 84\n"));
    assert_eq!(rs.fields.values().filter(|x| !x.optional).count(), 2);
}
