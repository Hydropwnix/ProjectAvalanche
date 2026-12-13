use ssx_content::{ContentId, Kind};

use super::{FIELDS, has};
use crate::api::{Arg, Args};
use crate::host::game::Catalog;
use crate::host::game::place::{
    EffectSpec, LightKind, LightSpec, LookSpec, ModelSpec, Node, PLACE_KINDS, Place, PlaceSpec,
};
use crate::value::ElementId;

pub(super) type Fields<'a> = &'a [(&'static str, Arg)];

pub(super) fn fields(a: &Args, i: usize) -> Fields<'_> {
    match a.fixed.get(i) {
        Some(Arg::Record(f)) => f,
        _ => &[],
    }
}

fn field<'a>(f: Fields<'a>, name: &str) -> Option<&'a Arg> {
    f.iter().find(|(k, _)| *k == name).map(|(_, a)| a)
}

fn given(f: Fields<'_>, name: &str) -> bool {
    field(f, name).is_some_and(|a| !matches!(a, Arg::Nil))
}

fn text(f: Fields<'_>, name: &str) -> Result<Option<String>, String> {
    match field(f, name) {
        None | Some(Arg::Nil) => Ok(None),
        Some(Arg::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{name}: a string expected")),
    }
}

pub(super) fn flag(f: Fields<'_>, name: &str) -> Result<Option<bool>, String> {
    match field(f, name) {
        None | Some(Arg::Nil) => Ok(None),
        Some(Arg::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{name}: a boolean expected")),
    }
}

fn number(f: Fields<'_>, name: &str) -> Result<Option<f32>, String> {
    match field(f, name) {
        None | Some(Arg::Nil) => Ok(None),
        Some(Arg::Num(n)) => Ok(Some(*n as f32)),
        Some(Arg::Int(n)) => Ok(Some(*n as f32)),
        Some(_) => Err(format!("{name}: a number expected")),
    }
}

fn point(f: Fields<'_>, name: &str) -> Result<Option<[f32; 3]>, String> {
    match field(f, name) {
        None | Some(Arg::Nil) => Ok(None),
        Some(Arg::Vec3(v)) => Ok(Some(v.map(|c| c as f32))),
        Some(_) => Err(format!("{name}: a point {{x, y, z}} expected")),
    }
}

fn id(f: Fields<'_>, name: &str, kind: Kind, catalog: &Catalog) -> Result<Option<ContentId>, String> {
    let Some(s) = text(f, name)? else { return Ok(None) };
    let id: ContentId = s.parse().map_err(|e| format!("{name}: {e}"))?;
    if id.kind() != kind {
        return Err(format!("{name}: {id} is not a {} id", kind.as_str()));
    }
    if !catalog.ids.contains_key(&id) {
        return Err(format!("{name}: {id}: no such id in the content"));
    }
    Ok(Some(id))
}

pub(super) fn local_rider(w: &crate::host::world::World) -> Option<ElementId> {
    let g = &w.game;
    g.frame.riders.iter().find(|r| r.local.is_some()).and_then(|r| g.rider_element(r.key))
}

const KIND_NAMES: [&str; 4] = ["an effect", "a light", "a model", "an object's look"];

fn kind_index(kind: u8) -> usize {
    match kind {
        b'e' => 0,
        b'l' => 1,
        b'm' => 2,
        _ => 3,
    }
}

pub(super) fn kind_of(spec: &PlaceSpec) -> u8 {
    match spec {
        PlaceSpec::Effect(_) => b'e',
        PlaceSpec::Light(_) => b'l',
        PlaceSpec::Model(_) => b'm',
        PlaceSpec::Look(_) => b'o',
    }
}

fn place(f: Fields<'_>, local: Option<ElementId>, catalog: &Catalog) -> Result<Option<Place>, String> {
    let named = ["at", "rider", "object"].into_iter().filter(|k| given(f, k)).collect::<Vec<_>>();
    match named.as_slice() {
        [] if given(f, "joint") || given(f, "near") => Err("joint and near go with rider and object".into()),
        [] => Ok(None),
        ["at"] => {
            if given(f, "joint") || given(f, "near") {
                return Err("at is a place of its own: no joint or near with it".into());
            }
            Ok(point(f, "at")?.map(Place::At))
        }
        ["rider"] => {
            let Some(Arg::Element(e)) = field(f, "rider") else { return Err("rider: an element expected".into()) };
            if local != Some(*e) {
                return Err(
                    "rider: only the local rider's joints are read (its pose the game evaluates in full)".into()
                );
            }
            if given(f, "near") {
                return Err("near goes with object, not rider".into());
            }
            let joint = text(f, "joint")?.unwrap_or_else(|| "Board".into());
            if joint.is_empty() {
                return Err("joint: a joint's name".into());
            }
            Ok(Some(Place::Rider { joint }))
        }
        ["object"] => {
            let object = id(f, "object", Kind::Object, catalog)?.ok_or("object: an object id")?;
            let near = point(f, "near")?.ok_or("object: name near (the level's placement nearest to it)")?;
            if given(f, "joint") {
                return Err("joint goes with rider, not object".into());
            }
            Ok(Some(Place::Object { object, near }))
        }
        more => Err(format!("one place: {} named together", more.join(" and "))),
    }
}

fn node(f: Fields<'_>, old: Node) -> Result<Node, String> {
    Ok(Node {
        position: point(f, "position")?.unwrap_or(old.position),
        rotation: point(f, "rotation")?.unwrap_or(old.rotation),
        scale: number(f, "scale")?.unwrap_or(old.scale),
    })
}

pub(super) fn spec(
    kind: u8,
    f: Fields<'_>,
    old: Option<&PlaceSpec>,
    local: Option<ElementId>,
    catalog: &Catalog,
) -> Result<PlaceSpec, String> {
    let what = KIND_NAMES[kind_index(kind)];
    for (name, a) in f {
        if matches!(a, Arg::Nil) {
            continue;
        }
        if let Some((_, _, kinds)) = FIELDS.iter().find(|(n, ..)| n == name)
            && !has(kinds, kind)
        {
            return Err(format!("{name} is no field of {what}"));
        }
        if old.is_some() && ["particles", "effect", "kind"].contains(name) {
            return Err(format!("{name} stays as made: make a new {}", PLACE_KINDS[kind_index(kind)]));
        }
        if old.is_some() && *name == "object" && matches!(kind, b'm' | b'o') {
            return Err(format!("object stays as made: make a new {}", PLACE_KINDS[kind_index(kind)]));
        }
    }
    let place = if matches!(kind, b'e' | b'l') { place(f, local, catalog)? } else { None };
    Ok(match (kind, old) {
        (b'e', old) => {
            let old = match old {
                Some(PlaceSpec::Effect(e)) => Some(e),
                _ => None,
            };
            let particles = match old {
                Some(e) => e.particles.clone(),
                None => id(f, "particles", Kind::Particles, catalog)?.ok_or("particles: a particle system's id")?,
            };
            if ssx_content::particles::is_spray(&particles) {
                return Err(format!("particles: {particles} is a spray table, not a system"));
            }
            let place = place.or_else(|| old.map(|e| e.place.clone())).ok_or("a place: at, rider or object")?;
            let effect = match old {
                Some(e) => e.effect.clone(),
                None => text(f, "effect")?,
            };
            PlaceSpec::Effect(EffectSpec {
                particles,
                effect,
                place,
                node: node(f, old.map_or_else(Node::default, |e| e.node))?,
            })
        }
        (b'l', old) => {
            let old = match old {
                Some(PlaceSpec::Light(l)) => Some(l),
                _ => None,
            };
            let mut l = match old {
                Some(l) => l.clone(),
                None => {
                    let kind = text(f, "kind")?.ok_or("kind: point, spot or box")?;
                    let kind = LightKind::parse(&kind).ok_or("kind: point, spot or box")?;
                    LightSpec::new(kind, place.clone().ok_or("a place: at, rider or object")?)
                }
            };
            if let Some(p) = place {
                l.place = p;
            }
            light(f, &mut l, catalog)?;
            PlaceSpec::Light(l)
        }
        (b'm', old) => {
            let old = match old {
                Some(PlaceSpec::Model(m)) => Some(m),
                _ => None,
            };
            let object = match old {
                Some(m) => m.object.clone(),
                None => id(f, "object", Kind::Object, catalog)?.ok_or("object: a game object's id")?,
            };
            let at = match (point(f, "at")?, old) {
                (Some(p), _) => p,
                (None, Some(m)) => m.at,
                (None, None) => return Err("at: where the model stands".into()),
            };
            let size = point(f, "size")?.or(old.map(|m| m.scale)).unwrap_or([1.0; 3]);
            if size.iter().any(|s| *s <= 0.0) {
                return Err("size: every axis more than 0".into());
            }
            PlaceSpec::Model(ModelSpec {
                object,
                at,
                rotation: point(f, "rotation")?.or(old.map(|m| m.rotation)).unwrap_or([0.0; 3]),
                scale: size,
                ao: number(f, "ao")?.or(old.map(|m| m.ao)).unwrap_or(1.0),
            })
        }
        (_, old) => {
            let old = match old {
                Some(PlaceSpec::Look(o)) => Some(o),
                _ => None,
            };
            let object = match old {
                Some(o) => o.object.clone(),
                None => id(f, "object", Kind::Object, catalog)?.ok_or("object: an object of the running level")?,
            };
            let near = match (point(f, "near")?, number(f, "radius")?) {
                (Some(p), Some(r)) => Some((p, r)),
                (None, None) => old.and_then(|o| o.near),
                _ => return Err("near and radius go together".into()),
            };
            let ao = number(f, "ao")?.or(old.and_then(|o| o.ao));
            let visible = flag(f, "visible")?.or(old.and_then(|o| o.visible));
            if ao.is_none() && visible.is_none() {
                return Err("a look sets ao or visible".into());
            }
            PlaceSpec::Look(LookSpec { object, near, ao, visible })
        }
    })
}

fn light(f: Fields<'_>, l: &mut LightSpec, catalog: &Catalog) -> Result<(), String> {
    l.node = node(f, l.node)?;
    l.node.scale = 1.0;
    if let Some(Arg::Int(c)) = field(f, "colour") {
        l.colour = u32::try_from(*c).map_err(|_| "colour: 0xRRGGBB")?;
    }
    let set = |v: &mut f32, name: &str| -> Result<(), String> {
        if let Some(n) = number(f, name)? {
            *v = n;
        }
        Ok(())
    };
    set(&mut l.diffuse, "diffuse")?;
    set(&mut l.specular, "specular")?;
    set(&mut l.inner, "inner")?;
    set(&mut l.outer, "outer")?;
    set(&mut l.falloff, "falloff")?;
    set(&mut l.cone, "cone")?;
    set(&mut l.penumbra, "penumbra")?;
    set(&mut l.dropoff, "dropoff")?;
    set(&mut l.width, "width")?;
    set(&mut l.height, "height")?;
    if let Some(b) = flag(f, "specularOn")? {
        l.specular_on = b;
    }
    if let Some(p) = id(f, "projection", Kind::Texture, catalog)? {
        l.projection = Some(p);
    }
    if l.inner > l.outer {
        return Err(format!("inner {} is past outer {}", l.inner, l.outer));
    }
    match l.kind {
        LightKind::Point | LightKind::Spot if l.projection.is_some() => {
            Err(format!("projection: a {} light projects nothing (a box does)", l.kind.as_str()))
        }
        LightKind::Point if given(f, "cone") || given(f, "width") || given(f, "height") || given(f, "dropoff") => {
            Err("a point light has no cone, width, height or drop-off".into())
        }
        LightKind::Spot if l.cone < 1.0 => Err("cone: a spot's cone, 1 to 179 degrees".into()),
        LightKind::Spot if l.penumbra > 90.0 => Err("penumbra: a spot's, 0 to 90 degrees".into()),
        LightKind::Spot if given(f, "width") || given(f, "height") => Err("a spot light has no width or height".into()),
        LightKind::Box if l.width <= 0.0 || l.height <= 0.0 => Err("width and height: a box's, more than 0".into()),
        LightKind::Box if given(f, "cone") || given(f, "dropoff") => Err("a box light has no cone or drop-off".into()),
        _ => Ok(()),
    }
}
