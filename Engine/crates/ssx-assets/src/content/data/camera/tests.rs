use glam::Vec3;
use ssx_formats::ant::{Asset, FieldDesc, Object, Schema, Stream, Struct, TypeDesc, Value};

use super::{Bound, CameraPresets, Entry, Use};

fn field(name: &str) -> FieldDesc {
    FieldDesc {
        index: 0,
        name: name.into(),
        type_id: 0,
        type_index: 0,
        size: 4,
        offset: 0,
        count: 1,
        flags: 0,
        align: 4,
        run: 1,
    }
}

fn class(name: &str) -> TypeDesc {
    TypeDesc {
        id: 0,
        name: name.into(),
        first_index: 0,
        last_index: 1,
        size: 0x20,
        align: 4,
        flags: [0; 4],
        fields: vec![field("__name"), field("Default")],
        empty_slots: Vec::new(),
    }
}

fn bundle(entries: &[(&str, Entry)]) -> Stream {
    let schema = Schema { types: vec![class("FloatAsset"), class("BoolAsset"), class("Vector3Asset")] };
    let assets = entries
        .iter()
        .map(|(name, e)| {
            let (type_index, v) = match *e {
                Entry::Float(x) => (0, Value::Float(x)),
                Entry::Bool(b) => (1, Value::Bool(b)),
                Entry::Vector3(v) => (2, Value::Vector3(v.to_array())),
            };
            let body = Struct { type_index, values: vec![Value::String((*name).into()), v] };
            Asset { blob_offset: 0, object: Object { data_offset: 0x20, unk_1e: 0, body } }
        })
        .collect();
    Stream { unk_load_arena_size: 0, schema, assets }
}

fn with(name: &str, e: Entry) -> Vec<(&'static str, Entry)> {
    let mut v = CameraPresets::DISC.entries();
    v.iter_mut().filter(|(n, _)| *n == name).for_each(|(_, x)| *x = e);
    v
}

#[test]
fn the_table_names_each_preset_once_and_the_disc_values_hold() {
    let t = CameraPresets::TABLE;
    assert_eq!(t.len(), 97);
    let names: std::collections::BTreeSet<_> = t.iter().map(|p| p.name).collect();
    assert_eq!(names.len(), t.len());
    let reach = |u| t.iter().filter(|p| p.reaches == u).count();
    assert_eq!((reach(Use::View), reach(Use::Presentation)), (83, 14));
    let (p, problems) = CameraPresets::from_stream(&bundle(&CameraPresets::DISC.entries()));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(p, CameraPresets::DISC);
    assert!(p.differences().is_empty());
}

#[test]
fn a_value_in_its_bound_is_read() {
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraDistance", Entry::Float(8.0))));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(p.distance, 8.0);
    assert_eq!(p.differences(), ["FLT_CameraDistance: 6.0 → 8.0"]);
}

#[test]
fn hostile_values_keep_the_disc_s() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -1.0, 8000.0] {
        let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraDistanceAir", Entry::Float(bad))));
        assert_eq!((p.distance_air, problems.len()), (6.9, 1), "{bad}: {problems:?}");
    }
    let v = Entry::Vector3(Vec3::new(0.05, f32::NAN, 0.05));
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("VEC_CameraTutorialJitterOffsetScale", v)));
    assert_eq!((p.tutorial_jitter_offset_scale, problems.len()), (CameraPresets::DISC.tutorial_jitter_offset_scale, 1));
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraPitchOffset", Entry::Bool(true))));
    assert_eq!((p.pitch_offset, problems.len()), (-0.12, 1), "{problems:?}");
    let mut v = CameraPresets::DISC.entries();
    v.retain(|(n, _)| *n != "FLT_CameraLookAheadDistance");
    assert_eq!(CameraPresets::from_stream(&bundle(&v)).1.len(), 1);
    let mut v = CameraPresets::DISC.entries();
    v.push(("FLT_CameraLookAheadDistance", Entry::Float(10.0)));
    let (p, problems) = CameraPresets::from_stream(&bundle(&v));
    assert_eq!((p.lookahead, problems.len()), (75.0, 1));
}

#[test]
fn the_cross_checks_take_the_disc_s_group() {
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraFOVMaxPreset", Entry::Float(125.0))));
    assert_eq!((p.fov_max, problems.len()), (105.0, 1), "{problems:?}");
    let (p, _) = CameraPresets::from_stream(&bundle(&with("FLT_CameraFOVMaxPreset", Entry::Float(115.0))));
    assert_eq!(p.fov_max, 115.0);
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraFOVMinPreset", Entry::Float(110.0))));
    assert_eq!((p.fov_min, problems.len()), (90.0, 1));
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraDistanceMaster", Entry::Float(0.01))));
    assert_eq!((p.distance_master, problems.len()), (6.4, 1));
    let (p, problems) =
        CameraPresets::from_stream(&bundle(&with("FLT_CameraNearPlaneGroundPreset", Entry::Float(9.0))));
    assert_eq!((p.near_plane, problems.len()), (9.0, 0), "below the far plane: {problems:?}");
    let (p, problems) = CameraPresets::from_stream(&bundle(&with("FLT_CameraFarPlanePreset", Entry::Float(0.4))));
    assert_eq!((p.near_plane, p.far_plane, problems.len()), (0.5, 8000.0, 1), "{problems:?}");
    let v = with("FLT_CameraLayerCarvingMinSpeedPreset", Entry::Float(70.0));
    let (p, problems) = CameraPresets::from_stream(&bundle(&v));
    assert_eq!((p.layer_carving_min_speed, problems.len()), (15.0, 1));
}

#[test]
fn the_bounds_edges() {
    assert!(Bound::Unit.check(0.0).is_ok() && Bound::Unit.check(1.0).is_ok());
    assert!(Bound::Unit.check(1.000_001).is_err() && Bound::Unit.check(-0.000_001).is_err());
    assert!(Bound::Fov.check(0.0).is_err() && Bound::Fov.check(180.0).is_err() && Bound::Fov.check(179.9).is_ok());
    assert!(Bound::Far.check(8000.0).is_ok() && Bound::Far.check(8000.5).is_err());
    assert!(Bound::Clamp.check(std::f32::consts::PI).is_err() && Bound::Hinge.check(99_999.0).is_ok());
    assert!(Bound::Any.check(f32::NAN).is_err(), "no bound takes a NaN");
    assert!(CameraPresets::check(&bundle(&CameraPresets::DISC.entries())).is_ok());
}

#[test]
fn the_schema_bounds_the_default_as_the_reader() {
    use ssx_content::data::Class;
    use ssx_content::data::check::scalar;
    use ssx_content::data::schema::{FieldSchema, FieldType, RecordSchema, Scalar};
    let float = FieldType::Scalar(Scalar::Float { min: -1e9, max: 1e9, f32: true });
    let schema = |name: &str, ty: FieldType| {
        let mut s = RecordSchema::new(name);
        let f = FieldSchema { ty, class: Class::View, source: "the disc".into(), note: String::new(), optional: false };
        s.fields.insert("Default".into(), f);
        s
    };
    let fov = super::Preset::of("FloatAsset", "FLT_CameraFOVMinPreset").unwrap();
    let s = fov.schema(schema("FloatAsset", float.clone()));
    let FieldType::Scalar(sc) = &s.fields["Default"].ty else { panic!("{s:?}") };
    let ok = |x: f64| scalar(sc, &toml::Value::Float(x)).is_ok();
    assert!(ok(90.0) && ok(f64::from(0f32.next_up())) && ok(f64::from(180f32.next_down())));
    assert!(!ok(0.0) && !ok(180.0) && !ok(-1.0) && !ok(1e-50), "the ends, below, onto the open end");
    assert!(!ok(f64::NAN) && !ok(f64::INFINITY) && !ok(f64::NEG_INFINITY));
    assert_eq!(s.fields["Default"].source, "the camera presets' reader: (0, 180)");
    let sway = super::Preset::of("Vector3Asset", "VEC_CameraTutorialSwayOffsetScale").unwrap();
    let s = sway.schema(schema("Vector3Asset", FieldType::Tuple(vec![float.clone(); 3])));
    let FieldType::Tuple(items) = &s.fields["Default"].ty else { panic!("{s:?}") };
    let (lo, hi) = Bound::Offset.range();
    let bounded = FieldType::Scalar(Scalar::Float { min: f64::from(lo), max: f64::from(hi), f32: true });
    assert!(items.len() == 3 && items.iter().all(|t| *t == bounded));
    let flag = super::Preset::of("BoolAsset", "BLN_CameraEnableSenseOfSpeed").unwrap();
    let bool_schema = schema("BoolAsset", FieldType::Scalar(Scalar::Bool));
    assert_eq!(flag.schema(bool_schema.clone()), bool_schema, "a bool is the disc's schema");
    assert!(
        super::Preset::of("FloatAsset", "FLT_DegToRad").is_none()
            && super::Preset::of("BoolAsset", "FLT_CameraDistance").is_none()
    );
}
