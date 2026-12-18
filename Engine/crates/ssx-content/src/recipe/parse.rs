use toml::Value;

use super::{MAX_SIDE, Recipe, RecipeSubject, Target};
use crate::glob::Pattern;
use crate::item::ItemId;
use crate::item::generated::GeneratedId;
use crate::live::view::{self, MAX_ITEMS, Named, Orbit, Subject, ViewSpec, Worn};
use crate::{ContentId, Kind};

pub const KEYS: [&str; 15] = [
    "rider", "suit", "board", "gear", "item", "model", "material", "object", "anim", "hold", "lighting", "camera",
    "wearer", "width", "height",
];

pub const ID_KEYS: [(&str, &[Kind]); 10] = [
    ("rider", &[Kind::Character]),
    ("suit", &[Kind::Gear]),
    ("board", &[Kind::Board]),
    ("item", &[Kind::Gear, Kind::Board]),
    ("model", &[Kind::Model]),
    ("material", &[Kind::Material]),
    ("object", &[Kind::Object]),
    ("anim", &[Kind::Anim]),
    ("lighting", &[Kind::Lighting]),
    ("wearer", &[Kind::Character]),
];

pub const GEAR_KINDS: &[Kind] = &[Kind::Gear];

pub const CAMERA_KEYS: [&str; 4] = ["yaw", "pitch", "distance", "target"];

fn kinds_of(key: &str) -> &'static [Kind] {
    ID_KEYS.iter().find(|(k, _)| *k == key).map_or(&[], |(_, kinds)| kinds)
}

fn target(key: &str) -> Result<Target, String> {
    match ContentId::parse(key) {
        Ok(id) if id.kind() == Kind::Texture => return Ok(Target::Id(id)),
        Ok(id) => return Err(format!("{id}: a rendered picture replaces a texture, not a {}", id.kind())),
        Err(_) if !key.contains(['*', '?', '[']) => {}
        Err(_) => {
            let (namespace, rest) = key.split_once(':').ok_or("a pattern is `<namespace>:texture/<path pattern>`")?;
            let path = rest.strip_prefix("texture/").ok_or("a pattern is `<namespace>:texture/<path pattern>`")?;
            if !crate::id::valid_namespace(namespace) {
                return Err(format!("bad namespace {}", ssx_core::text::quoted(namespace)));
            }
            if path.is_empty() || path.split('/').any(str::is_empty) {
                return Err("an empty segment in the path pattern".into());
            }
            let pattern = Pattern::parse(path)?;
            return Ok(Target::Pattern { text: key.to_string(), namespace: namespace.to_string(), path: pattern });
        }
    }
    ContentId::parse(key).map(Target::Id).map_err(|e| e.to_string())
}

fn text<'a>(t: &'a toml::Table, key: &str) -> Result<Option<&'a str>, String> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{key}: a string expected")),
    }
}

fn id_of(key: &str, s: &str, kinds: &[Kind]) -> Result<ContentId, String> {
    if GeneratedId::is_generated_text(s) {
        return Err(format!("{key}: {s} is a generated item (a player's); a recipe renders content"));
    }
    if ItemId::is_item_text(s) {
        return Err(format!("{key}: {s} is a run-time item (a player's); a recipe renders content"));
    }
    let id: ContentId = s.parse().map_err(|e| format!("{key}: {e}"))?;
    if !kinds.contains(&id.kind()) {
        let names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
        return Err(format!("{key}: {id} is not a {} id", names.join(" or ")));
    }
    Ok(id)
}

fn id(t: &toml::Table, key: &str) -> Result<Option<ContentId>, String> {
    text(t, key)?.map(|s| id_of(key, s, kinds_of(key))).transpose()
}

fn number(v: &Value, key: &str) -> Result<f32, String> {
    let n = match v {
        Value::Float(f) => *f,
        Value::Integer(i) => *i as f64,
        _ => return Err(format!("{key}: a number expected")),
    };
    if n.is_finite() && n.abs() <= f64::from(f32::MAX) {
        Ok(n as f32)
    } else {
        Err(format!("{key}: {n} is not finite"))
    }
}

fn side(t: &toml::Table, key: &str) -> Result<u32, String> {
    match t.get(key) {
        Some(Value::Integer(n)) if (1..=i64::from(MAX_SIDE)).contains(n) => Ok(*n as u32),
        Some(Value::Integer(n)) => Err(format!("{key}: {n} pixels (1 to {MAX_SIDE} a side)")),
        Some(_) => Err(format!("{key}: a whole number of pixels expected")),
        None => Err(format!("no {key} (1 to {MAX_SIDE} pixels)")),
    }
}

fn gear(t: &toml::Table) -> Result<Vec<Worn>, String> {
    let list = match t.get("gear") {
        None => return Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= MAX_ITEMS => a,
        Some(_) => return Err(format!("gear: a list of at most {MAX_ITEMS} gear ids expected")),
    };
    let mut out = Vec::with_capacity(list.len());
    for (i, v) in list.iter().enumerate() {
        let s = v.as_str().ok_or("gear: a list of gear ids expected")?;
        out.push(Worn::Content(id_of(&format!("gear[{}]", i + 1), s, GEAR_KINDS)?));
    }
    Ok(out)
}

fn camera(t: &toml::Table) -> Result<Orbit, String> {
    let c = match t.get("camera") {
        None => return Ok(Orbit::default()),
        Some(Value::Table(c)) => c,
        Some(_) => return Err("camera: a table of yaw, pitch, distance and target expected".into()),
    };
    if let Some(k) = c.keys().find(|k| !CAMERA_KEYS.contains(&k.as_str())) {
        return Err(format!("camera: unknown key {} ({})", ssx_core::text::quoted(k), CAMERA_KEYS.join(", ")));
    }
    let num = |k: &str| c.get(k).map(|v| number(v, &format!("camera.{k}"))).transpose();
    let target = match c.get("target") {
        None => None,
        Some(Value::Array(a)) if a.len() == 3 => {
            let v: Vec<f32> = a.iter().map(|x| number(x, "camera.target")).collect::<Result<_, _>>()?;
            Some([v[0], v[1], v[2]])
        }
        Some(_) => return Err("camera.target: three numbers expected".into()),
    };
    Ok(Orbit {
        yaw: num("yaw")?.unwrap_or(0.0),
        pitch: num("pitch")?.unwrap_or(0.0),
        distance: num("distance")?,
        target,
    })
}

pub fn parse(key: &str, t: &toml::Table) -> Result<Recipe, String> {
    if let Some(k) = t.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!("unknown key {} ({})", ssx_core::text::quoted(k), KEYS.join(", ")));
    }
    let target = target(key)?;
    let opt = |k: &str| text(t, k)?.map(|s| id_of(k, s, kinds_of(k)).map(Worn::Content)).transpose();
    let dress: Vec<Worn> = [opt("suit")?, opt("board")?].into_iter().flatten().chain(gear(t)?).collect();
    let named = Named {
        rider: id(t, "rider")?,
        dress,
        item: opt("item")?,
        model: id(t, "model")?,
        material: id(t, "material")?,
        object: id(t, "object")?,
    };
    let wearer = id(t, "wearer")?;
    let hold = t.get("hold").map(|v| number(v, "hold")).transpose()?;
    let anim = id(t, "anim")?;
    let hold = hold.or(anim.as_ref().map(|_| 0.0));
    let clip = view::clip(anim, hold)?;
    let lighting = id(t, "lighting")?;
    let (subject, checked_subject) = match view::compose(named)? {
        Some(_) if wearer.is_some() => {
            return Err("wearer goes with a recipe that names no subject (the look the game pictures)".into());
        }
        Some(s) => (None, s),
        None => (Some(wearer.clone()), Subject::Look { look: 0, rider: wearer }),
    };
    let spec = ViewSpec { subject: checked_subject, clip, lighting, orbit: camera(t)? }.checked()?;
    let subject = match subject {
        Some(wearer) => RecipeSubject::Pictured { wearer },
        None => RecipeSubject::Named(spec.subject),
    };
    let (width, height) = (side(t, "width")?, side(t, "height")?);
    Ok(Recipe { target, subject, clip: spec.clip, lighting: spec.lighting, orbit: spec.orbit, width, height })
}
