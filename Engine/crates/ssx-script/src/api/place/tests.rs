use ssx_content::ContentId;

use super::options::spec;
use crate::api::Arg;
use crate::host::game::place::{LightKind, Place, PlaceSpec};
use crate::host::game::{Catalog, ContentMeta};
use crate::value::ElementId;

const LOCAL: ElementId = ElementId(7);

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    for id in [
        "ssx:particles/fx/lynx/fx_spray_carve",
        "ssx:particles/snowspray/base_snowspray",
        "ssx:object/sign_a",
        "ssx:texture/worlds/textures/markings_skull_deathzone_diff",
        "ssx:texture/frontend/textures/fe_background",
    ] {
        let meta = ContentMeta { source: "ssx".into(), layer: "base" };
        c.ids.insert(id.parse::<ContentId>().expect("an id"), meta);
    }
    c
}

fn s(v: &str) -> Arg {
    Arg::Str(v.into())
}

fn p(x: f64, y: f64, z: f64) -> Arg {
    Arg::Vec3([x, y, z])
}

fn make(kind: u8, fields: Vec<(&'static str, Arg)>) -> Result<PlaceSpec, String> {
    spec(kind, &fields, None, Some(LOCAL), &catalog())
}

fn fx() -> (&'static str, Arg) {
    ("particles", s("ssx:particles/fx/lynx/fx_spray_carve"))
}

fn at() -> (&'static str, Arg) {
    ("at", p(0.0, 0.0, 0.0))
}

fn tex() -> (&'static str, Arg) {
    ("projection", s("ssx:texture/worlds/textures/markings_skull_deathzone_diff"))
}

fn refused(kind: u8, fields: Vec<(&'static str, Arg)>, why: &str) {
    let e = make(kind, fields).expect_err("refused");
    assert!(e.contains(why), "{e:?} has no {why:?}");
}

#[test]
fn each_kind_reads_its_fields() {
    let e = make(b'e', vec![("particles", s("ssx:particles/fx/lynx/fx_spray_carve")), ("at", p(1.0, 2.0, 3.0))]);
    assert!(matches!(e, Ok(PlaceSpec::Effect(ref x)) if x.place == Place::At([1.0, 2.0, 3.0]) && x.effect.is_none()));
    let l = make(b'l', vec![("kind", s("spot")), ("rider", Arg::Element(LOCAL)), ("cone", Arg::Num(40.0))]);
    let Ok(PlaceSpec::Light(l)) = l else { panic!("a spot: {l:?}") };
    assert_eq!((l.kind, l.cone, l.place), (LightKind::Spot, 40.0, Place::Rider { joint: "Board".into() }));
    assert_eq!((l.outer, l.inner, l.falloff, l.diffuse, l.specular, l.specular_on), (1.0, 0.0, 1.0, 1.0, 1.0, false));
    let m = make(b'm', vec![("object", s("ssx:object/sign_a")), ("at", p(0.0, 0.0, 0.0)), ("size", p(2.0, 2.0, 2.0))]);
    assert!(matches!(m, Ok(PlaceSpec::Model(ref x)) if x.scale == [2.0; 3] && x.ao == 1.0));
    let o = make(b'o', vec![("object", s("ssx:object/sign_a")), ("visible", Arg::Bool(false))]);
    assert!(matches!(o, Ok(PlaceSpec::Look(ref x)) if x.visible == Some(false) && x.near.is_none()));
}

#[test]
fn ids_are_the_contents_and_of_their_fields_kind() {
    refused(b'e', vec![("particles", s("ssx:particles/fx/lynx/none")), ("at", p(0.0, 0.0, 0.0))], "no such id");
    refused(b'e', vec![("particles", s("ssx:object/sign_a")), ("at", p(0.0, 0.0, 0.0))], "is not a particles id");
    refused(b'e', vec![("particles", s("ssx:particles/snowspray/base_snowspray")), ("at", p(0.0, 0.0, 0.0))], "spray");
    refused(b'm', vec![("object", s("ssx:object/none")), ("at", p(0.0, 0.0, 0.0))], "no such id");
    refused(b'o', vec![("object", s("not an id")), ("ao", Arg::Num(0.5))], "object:");
}

#[test]
fn a_kind_takes_its_own_fields_and_one_place() {
    refused(b'e', vec![fx(), ("at", p(0.0, 0.0, 0.0)), ("width", Arg::Num(1.0))], "width is no field of an effect");
    refused(
        b'm',
        vec![("object", s("ssx:object/sign_a")), ("at", p(0.0, 0.0, 0.0)), ("visible", Arg::Bool(true))],
        "visible",
    );
    refused(b'e', vec![fx()], "a place");
    refused(b'e', vec![fx(), ("at", p(0.0, 0.0, 0.0)), ("rider", Arg::Element(LOCAL))], "one place");
    refused(b'e', vec![fx(), ("at", p(0.0, 0.0, 0.0)), ("joint", s("Head"))], "no joint or near");
    refused(b'e', vec![fx(), ("rider", Arg::Element(ElementId(8)))], "only the local rider");
    refused(b'e', vec![fx(), ("object", s("ssx:object/sign_a"))], "name near");
    refused(b'o', vec![("object", s("ssx:object/sign_a"))], "ao or visible");
    refused(
        b'o',
        vec![("object", s("ssx:object/sign_a")), ("near", p(0.0, 0.0, 0.0)), ("ao", Arg::Num(1.0))],
        "together",
    );
    refused(
        b'm',
        vec![("object", s("ssx:object/sign_a")), ("at", p(0.0, 0.0, 0.0)), ("size", p(1.0, 0.0, 1.0))],
        "size",
    );
}

#[test]
fn a_light_is_checked_against_its_kind() {
    refused(b'l', vec![at()], "kind: point, spot or box");
    refused(b'l', vec![("kind", s("spot")), at()], "a spot's cone");
    refused(b'l', vec![("kind", s("spot")), at(), ("cone", Arg::Num(30.0)), ("penumbra", Arg::Num(91.0))], "penumbra");
    refused(b'l', vec![("kind", s("box")), at(), ("width", Arg::Num(1.0))], "width and height");
    refused(b'l', vec![("kind", s("point")), at(), ("cone", Arg::Num(30.0))], "a point light has no cone");
    refused(b'l', vec![("kind", s("point")), at(), ("inner", Arg::Num(5.0)), ("outer", Arg::Num(2.0))], "past outer");
    refused(b'l', vec![("kind", s("spot")), at(), ("cone", Arg::Num(30.0)), tex()], "projects nothing");
    let boxed = make(b'l', vec![("kind", s("box")), at(), ("width", Arg::Num(2.0)), ("height", Arg::Num(1.0)), tex()]);
    assert!(matches!(boxed, Ok(PlaceSpec::Light(ref l)) if l.projection.is_some()));
}

#[test]
fn a_change_keeps_what_is_made() {
    let made = make(b'e', vec![("particles", s("ssx:particles/fx/lynx/fx_spray_carve")), ("at", p(0.0, 0.0, 0.0))])
        .expect("an effect");
    let change = |fields: Vec<(&'static str, Arg)>| spec(b'e', &fields, Some(&made), Some(LOCAL), &catalog());
    let e = change(vec![("particles", s("ssx:particles/fx/lynx/fx_spray_carve"))]).expect_err("refused");
    assert!(e.contains("stays as made"), "{e}");
    let moved = change(vec![("at", p(5.0, 0.0, 0.0)), ("scale", Arg::Num(2.0))]).expect("moved");
    assert!(matches!(moved, PlaceSpec::Effect(ref x) if x.place == Place::At([5.0, 0.0, 0.0]) && x.node.scale == 2.0));
    let model = make(b'm', vec![("object", s("ssx:object/sign_a")), ("at", p(0.0, 0.0, 0.0))]).expect("a model");
    let e = spec(b'm', &[("object", s("ssx:object/sign_a"))], Some(&model), Some(LOCAL), &catalog()).expect_err("kept");
    assert!(e.contains("object stays as made"), "{e}");
}
