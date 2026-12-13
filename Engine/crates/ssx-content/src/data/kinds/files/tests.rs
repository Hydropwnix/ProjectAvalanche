use super::super::probe::{paths, refused_outside};
use super::*;
use crate::data::Scalar;

#[track_caller]
fn described(rs: &RecordSchema) {
    for (path, x) in rs.flat() {
        assert!(!matches!(x.ty, FieldType::Scalar(Scalar::Fixed(_))), "{}: {path} has no type", rs.name);
    }
}

#[track_caller]
fn covered(rs: &RecordSchema, samples: &[&str], prefix: &[&str], reader: &dyn Fn(&str) -> bool) {
    described(rs);
    let mut given = Vec::new();
    for s in samples {
        given.extend(refused_outside(rs, s, prefix, reader).unwrap_or_else(|e| panic!("{e}\n{s}")));
    }
    for p in paths(rs) {
        assert!(given.contains(&p), "{}: {p} is in no sample the reader takes", rs.name);
    }
}

const OBJECT: &str = r#"
model = "rocks:model/boulder"
lod_thresholds = [0.4, 0.2]
material = "rocks:material/rest"
collision = "none"
controller = "ssx:script/scripts/active_onload_default"
[materials]
"Rock" = "ssx:material/rock_basalt_mat"
[audio]
type = "GenericObject"
sub_type = "Rock"
[rigid_body]
offset = [0.0, 1.0, 0.0]
axis = [0.0, 1.0, 0.0]
half_height = 1.0
radius = 0.5
fat = 0.1
inv_mass = 0.01
inv_inertia = [0.1, 0.1, 0.1]
max_speed = 30.0
max_angular_speed = 10.0
linear_damping = 0.1
angular_damping = 0.1
material = [0.2, 0.2, 0.1]
"#;

#[test]
fn the_object_schema_is_its_readers() {
    let rs = object();
    assert_eq!(rs.fields.len(), fields_of::<crate::object::RawObject>().len());
    let body: Vec<&str> = crate::object::RIGID_BODY_FIELDS.iter().map(|(n, _, _)| *n).collect();
    assert_eq!(body, fields_of::<crate::object::RigidBody>(), "the rigid body's table is its struct's fields");
    covered(&rs, &[OBJECT], &[], &|t| crate::object::parse_toml(t.as_bytes(), "o").is_ok());
    let tilted = OBJECT.replace("axis = [0.0, 1.0, 0.0]", "axis = [0.0, 1.1, 0.0]");
    assert!(crate::object::parse_toml(tilted.as_bytes(), "o").is_err());
}

const SKIES: [&str; 4] = [
    "type = \"cubemap\"\nequirect = \"sky/a.hdr\"\nface_size = 512\ntint = [1.0, 0.9, 0.8]\nexposure = 1.5\n\
     rotation = 90.0\nsun = true\nclouds = false\nmidground = true\nreflection = true\n",
    "type = \"cubemap\"\nfaces = [\"s/px.png\", \"s/nx.png\", \"s/py.png\", \"s/ny.png\", \"s/pz.png\", \"s/nz.png\"]\n\
     color = \"linear\"\n",
    "type = \"cubemap\"\ncube = \"sky/c.ktx2\"\ncolor = \"srgb\"\n",
    "type = \"dome\"\nmodel = \"p:model/dome\"\nmaterial = \"p:material/dome\"\nrotation = -30.0\nsun = false\n",
];

#[test]
fn the_sky_schema_is_its_readers() {
    let rs = sky();
    assert_eq!(rs.fields.len(), fields_of::<crate::sky::RawSky>().len());
    covered(&rs, &SKIES, &[], &|t| crate::sky::parse_toml(t.as_bytes(), "s").is_ok());
    for name in crate::sky::COLOR_ENCODINGS {
        let t = format!("type = \"cubemap\"\ncube = \"c.dds\"\ncolor = \"{name}\"\n");
        assert!(crate::sky::parse_toml(t.as_bytes(), "s").is_ok(), "{name}");
    }
}

const SCORE: &str = r#"type = "interactive"
bpm = 120
start = "intro"
[[layer]]
name = "drums"
[[section]]
name = "intro"
file = "music/intro.wav"
[[stinger]]
name = "tricky"
file = "music/tricky.wav"
[control.50]
section = "intro"
when = "bar"
hold = true
stinger = "tricky"
layers = { drums = 1.0 }
fade = 0.5
volume = 0.8
pitch = 1.0
stop = 2.0
"#;

#[test]
fn the_control_schema_is_its_readers() {
    let rs = music_action();
    assert_eq!(rs.fields.len(), fields_of::<crate::audio::RawAction>().len());
    let track: crate::ContentId = "ssx:music/pathfinder/ssxdd/0".parse().unwrap();
    covered(&rs, &[SCORE], &["control", "50"], &|t| {
        crate::audio::music::parse_toml(t.as_bytes(), Some(&track)).is_ok()
    });
    let (lo, hi) = crate::audio::CONTROL_LEVELS.into_inner();
    for (level, ok) in [(lo as i64, true), (hi as i64, true), (hi as i64 + 1, false), (-1, false)] {
        let t = SCORE.replace("[control.50]", &format!("[control.\"{level}\"]"));
        assert_eq!(crate::audio::music::parse_toml(t.as_bytes(), Some(&track)).is_ok(), ok, "{level}");
    }
}

#[test]
fn the_texture_settings_schema_is_its_readers() {
    let rs = texture_settings();
    assert_eq!(rs.fields.len(), fields_of::<crate::texture::TextureSettings>().len());
    for k in crate::texture::TextureKind::ALL {
        let t = format!("[\"rock.png\"]\nkind = \"{}\"\n", k.as_str());
        covered(&rs, &[&t], &["rock.png"], &|t| crate::texture::FolderSettings::parse(t.as_bytes(), "t").is_ok());
    }
}

const SONG: &str = r#"
type = "song"
file = "music/a.ogg"
Artist = "A"
Title = "B"
RaceIt = true
TrickIt = false
SurviveIt = true
menu = true
drops = ["ssx:drop/exp_alps_vorassay_drop_3"]
gain = 0.8
loop = [1.0, 4.0]
"#;
const OPENER: &str = "type = \"song\"\nfile = \"music/b.ogg\"\nopener = \"day\"\n";

#[test]
fn the_song_schema_is_its_reader() {
    let rs = music_song();
    assert_eq!(rs.fields.len(), fields_of::<crate::audio::music::RawSong>().len());
    covered(&rs, &[SONG, OPENER], &[], &|t| crate::audio::music::parse_toml(t.as_bytes(), None).is_ok());
    let list = music_playlist();
    assert_eq!(list.fields.len(), fields_of::<crate::audio::music::RawPlaylist>().len());
    let playlist = "type = \"playlist\"\nreplace = true\n[[song]]\nfile = \"music/a.ogg\"\nopener = \"once\"\n";
    covered(&list, &[playlist], &[], &|t| crate::audio::music::parse_toml(t.as_bytes(), None).is_ok());
}
