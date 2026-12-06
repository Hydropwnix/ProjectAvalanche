use mlua::Value;
use ssx_content::item::ItemId;
use ssx_content::live::view::{MadeLook, Worn};
use ssx_content::{ContentId, Kind};

use crate::api::{Arg, Args};
use crate::host::game::items::{MadeView, own_item};
use crate::host::game::view::{ClipMode, ClipSpec, MAX_ITEMS, Orbit, Subject, ViewSpec};

pub(super) struct Made<'a> {
    pub package: &'a str,
    pub items: &'a [MadeView],
}

impl Made<'_> {
    fn worn(&self, name: &str, s: &str, kinds: &[Kind]) -> Result<Worn, String> {
        let names = || kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(" or ");
        if ItemId::is_item_text(s) {
            let id = own_item(self.package, s).map_err(|e| format!("{name}: {e}"))?;
            let m = self.items.iter().find(|m| m.id == id).ok_or_else(|| format!("{name}: {id}: no such item"))?;
            if !kinds.contains(&m.base.kind()) {
                return Err(format!("{name}: {id} is made from {}, not a {}", m.base, names()));
            }
            let (base, textures, look) = (m.base.clone(), m.textures.clone(), m.look.clone());
            return Ok(Worn::Made(Box::new(MadeLook { id, base, textures, look })));
        }
        let id: ContentId = s.parse().map_err(|e| format!("{name}: {e}"))?;
        if !kinds.contains(&id.kind()) {
            return Err(format!("{name}: {id} is not a {} id", names()));
        }
        Ok(Worn::Content(id))
    }

    fn field(&self, f: Fields<'_>, name: &str, kinds: &[Kind]) -> Result<Option<Worn>, String> {
        text(f, name)?.map(|s| self.worn(name, &s, kinds)).transpose()
    }
}

pub(super) type Fields<'a> = &'a [(&'static str, Arg)];

pub(super) const NOTHING: &str = "nothing to show: a rider, an item, a model or an object";

const WHAT: [&str; 11] =
    ["rider", "suit", "board", "gear", "item", "model", "material", "object", "anim", "hold", "lighting"];

pub(super) struct Shown {
    subject: Subject,
    clip: Option<ClipSpec>,
    lighting: Option<ContentId>,
}

impl Shown {
    pub(super) fn with(self, orbit: Orbit) -> ViewSpec {
        ViewSpec { subject: self.subject, clip: self.clip, lighting: self.lighting, orbit }
    }
}

pub(super) fn fields(a: &Args, i: usize) -> Fields<'_> {
    match a.fixed.get(i) {
        Some(Arg::Record(f)) => f,
        _ => &[],
    }
}

fn field<'a>(f: Fields<'a>, name: &str) -> Option<&'a Arg> {
    f.iter().find(|(k, _)| *k == name).map(|(_, a)| a)
}

pub(super) fn text(f: Fields<'_>, name: &str) -> Result<Option<String>, String> {
    match field(f, name) {
        None => Ok(None),
        Some(Arg::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{name}: a string expected")),
    }
}

pub(super) fn side(f: Fields<'_>, name: &str) -> Result<u32, String> {
    match field(f, name) {
        Some(Arg::Int(n)) => u32::try_from(*n).map_err(|_| format!("{name}: {n} pixels")),
        _ => Err(format!("no {name}")),
    }
}

fn num(f: Fields<'_>, name: &str) -> Option<f32> {
    match field(f, name) {
        Some(Arg::Num(n)) => Some(*n as f32),
        _ => None,
    }
}

fn id(f: Fields<'_>, name: &str, kinds: &[Kind]) -> Result<Option<ContentId>, String> {
    let Some(s) = text(f, name)? else { return Ok(None) };
    let id: ContentId = s.parse().map_err(|e| format!("{name}: {e}"))?;
    if !kinds.contains(&id.kind()) {
        let names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        return Err(format!("{name}: {id} is not a {} id", names.join(" or ")));
    }
    Ok(Some(id))
}

fn gear(f: Fields<'_>, made: &Made<'_>) -> Result<Vec<Worn>, String> {
    let t = match field(f, "gear") {
        None => return Ok(Vec::new()),
        Some(Arg::Value(Value::Table(t))) if t.metatable().is_none() => t,
        Some(_) => return Err("gear: a list of gear ids expected".into()),
    };
    let n = t.raw_len();
    let mut keys = 0usize;
    for pair in t.clone().pairs::<Value, Value>() {
        pair.map_err(|e| format!("gear: {e}"))?;
        keys += 1;
        if keys > n || keys > MAX_ITEMS {
            return Err(format!("gear: a list of at most {MAX_ITEMS} gear ids expected"));
        }
    }
    let mut out = Vec::with_capacity(n);
    for k in 1..=n {
        let Ok(Value::String(s)) = t.raw_get::<Value>(k) else {
            return Err("gear: a list of gear ids expected".into());
        };
        let s = s.to_str().map_err(|_| "gear: an id is not UTF-8".to_string())?;
        out.push(made.worn(&format!("gear[{k}]"), &s, &[Kind::Gear])?);
    }
    Ok(out)
}

pub(super) fn shown(f: Fields<'_>, made: &Made<'_>) -> Result<Option<Shown>, String> {
    if !f.iter().any(|(k, _)| WHAT.contains(k)) {
        return Ok(None);
    }
    let rider = id(f, "rider", &[Kind::Character])?;
    let dress: Vec<Worn> = [made.field(f, "suit", &[Kind::Gear])?, made.field(f, "board", &[Kind::Board])?]
        .into_iter()
        .flatten()
        .chain(gear(f, made)?)
        .collect();
    let item = made.field(f, "item", &[Kind::Gear, Kind::Board])?;
    let model = id(f, "model", &[Kind::Model])?;
    let material = id(f, "material", &[Kind::Material])?;
    let object = id(f, "object", &[Kind::Object])?;
    if !dress.is_empty() && (rider.is_none() || item.is_some()) {
        return Err("suit, board and gear dress a rider (without an item)".into());
    }
    if material.is_some() && model.is_none() {
        return Err("material goes with a model".into());
    }
    let subject = match (rider, item, model, object) {
        (rider, Some(item), None, None) => Subject::Item { item, rider },
        (Some(rider), None, None, None) => Subject::Rider { rider, items: dress },
        (None, None, Some(model), None) => Subject::Model { model, material },
        (None, None, None, Some(object)) => Subject::Object { object },
        (None, None, None, None) => return Err(NOTHING.into()),
        _ => return Err("a view shows one subject: a rider or an item, a model, or an object".into()),
    };
    let clip = match (id(f, "anim", &[Kind::Anim])?, num(f, "hold")) {
        (Some(clip), hold) => {
            Some(ClipSpec { clip, mode: hold.map_or(ClipMode::Loop, |seconds| ClipMode::Hold { seconds }) })
        }
        (None, Some(_)) => return Err("hold goes with an anim".into()),
        (None, None) => None,
    };
    Ok(Some(Shown { subject, clip, lighting: id(f, "lighting", &[Kind::Lighting])? }))
}

pub(super) fn camera(f: Fields<'_>) -> Result<Option<Orbit>, String> {
    let c = match field(f, "camera") {
        None => return Ok(None),
        Some(Arg::Record(c)) => c.as_slice(),
        Some(_) => return Err("camera: a ViewCamera expected".into()),
    };
    let target = match field(c, "target") {
        Some(Arg::Vec3(v)) => Some(v.map(|x| x as f32)),
        _ => None,
    };
    Ok(Some(Orbit {
        yaw: num(c, "yaw").unwrap_or(0.0),
        pitch: num(c, "pitch").unwrap_or(0.0),
        distance: num(c, "distance"),
        target,
    }))
}
