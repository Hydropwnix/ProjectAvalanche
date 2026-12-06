use std::collections::BTreeMap;
use std::sync::Arc;

use mlua::Lua;
use ssx_content::live::{ImageRef, LiveId};
use ssx_content::rider::SLOTS;
use ssx_content::shader::look::{Finish, Glow, Look, Mask, Part};
use ssx_content::{ContentId, Kind};

use super::{ApiError, Args, Ctx, NameKind, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::look::SlotLook;
use crate::host::game::{record, text};
use crate::value::{NetValue, ValueLimits};

const fn spec(
    name: &'static str,
    needs: Need,
    params: &'static [Param],
    returns: &'static [Ty],
    call: super::Imp,
) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs, call }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const SLOT: Ty = Ty::Enum(&SLOTS);
const REASON: Ty = Ty::Str { max: MAX_REASON };
const DONE: &[Ty] = &[Ty::Bool, Ty::Opt(&REASON)];
const MAX_REASON: usize = 256;

pub static SPECS: &[Spec] = &[
    spec("look.set", Need::None, &[p("slot", SLOT), p("look", Ty::Value)], DONE, set),
    spec("look.clear", Need::None, &[p("slot", SLOT)], DONE, clear),
    spec("look.get", Need::None, &[p("slot", SLOT)], &[Ty::Value], get),
    spec(
        "image.fromTexture",
        Need::Textures,
        &[p("id", Ty::Name(NameKind::ContentId)), p("done", Ty::Function)],
        DONE,
        from_texture,
    ),
];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[];

// PORT(choice): a look's table is read as a copied value of at most 16 KiB, nested at most 4 deep, its strings at most
// 256 bytes (ids are at most 256): eight parts and eight masks take a few hundred bytes. The console had no scripts.
pub(super) const LOOK_LIMITS: ValueLimits =
    ValueLimits { max_bytes: 16 << 10, max_depth: 4, max_string: 256, elements: false };

fn no(reason: impl AsRef<str>) -> Result<Vec<Ret>, ApiError> {
    Ok(vec![Ret::Bool(false), Ret::Str(crate::env::cap(reason.as_ref(), MAX_REASON))])
}

fn slot_of(a: &Args) -> Result<u32, ApiError> {
    let name = a.str(0).ok_or("no slot")?;
    SLOTS.iter().position(|s| *s == name).map(|i| i as u32).ok_or_else(|| format!("{name}: not a slot").into())
}

fn set(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let slot = slot_of(&a)?;
    let value = match crate::value::from_lua(&a.value(1), &LOOK_LIMITS) {
        Ok(v) => v,
        Err(e) => return no(format!("look: {e}")),
    };
    let look = match look_of(&value).and_then(|l| l.checked(&ctx.package)) {
        Ok(l) => l,
        Err(e) => return no(e),
    };
    for (i, m) in look.masks.iter().enumerate() {
        if let ImageRef::Live(id @ LiveId::User { .. }) = &m.image {
            match super::files::check_user_image(ctx, id) {
                Ok(()) => {}
                Err(ApiError::Refused(why)) => return no(format!("look.masks[{}].image: {why}", i + 1)),
                Err(e) => return Err(e),
            }
        }
    }
    let host = ctx.host()?;
    let mut w = host.lock();
    if w.game.frame.shell.session {
        return no("a look is not set in a network session");
    }
    for (i, m) in look.masks.iter().enumerate() {
        let known = match &m.image {
            ImageRef::Content(id) => w.game.catalog.ids.contains_key(id),
            ImageRef::Live(id @ LiveId::Generated { .. }) => w.game.views.exists(id),
            ImageRef::Live(_) => true,
        };
        if !known {
            return no(format!("look.masks[{}].image: {}: no source provides it", i + 1, m.image));
        }
    }
    let hook = match &look.hook {
        Some(file) => match w.game.look.shaders.get(&ctx.package).and_then(|s| s.get(file)) {
            Some(Ok(text)) => Some((file.clone(), text.clone())),
            Some(Err(why)) => return no(format!("hook: {file}: {why}")),
            None => return no(format!("hook: {file} is not a .wgsl file the package declares in [shaders]")),
        },
        None => None,
    };
    let now = w.now;
    if let Err(e) = w.game.look.take_set(&ctx.package, now) {
        return no(e);
    }
    let s = Arc::new(SlotLook { package: ctx.package.clone(), look, hook });
    w.game.look.put(slot, Some(s));
    Ok(vec![Ret::Bool(true), Ret::Nil])
}

fn clear(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let slot = slot_of(&a)?;
    let host = ctx.host()?;
    let mut w = host.lock();
    if w.game.look.look(slot).is_none_or(|s| s.package != ctx.package) {
        return no(format!("{}: no look of this package", SLOTS[slot as usize]));
    }
    let now = w.now;
    if let Err(e) = w.game.look.take_set(&ctx.package, now) {
        return no(e);
    }
    w.game.look.put(slot, None);
    Ok(vec![Ret::Bool(true), Ret::Nil])
}

fn get(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let slot = slot_of(&a)?;
    let host = ctx.host()?;
    let w = host.lock();
    Ok(vec![match w.game.look.look(slot) {
        Some(s) if s.package == ctx.package => Ret::Value(look_value(&s.look)),
        _ => Ret::Nil,
    }])
}

fn from_texture(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = match a.str(0).ok_or("no id")?.parse::<ContentId>() {
        Ok(id) if id.kind() == Kind::Texture => id,
        Ok(id) => return no(format!("{id}: not a texture id")),
        Err(e) => return no(e.to_string()),
    };
    let f = a.func(1).ok_or("no function")?;
    let host = ctx.host()?;
    {
        let mut w = host.lock();
        if !w.game.catalog.ids.contains_key(&id) {
            return no(format!("{id}: no source provides it"));
        }
        let now = w.now;
        if let Err(e) = w.game.look.read_allowed(&ctx.package, now) {
            return no(e);
        }
    }
    let callback = super::meta::callback(lua, f)?;
    let mut w = host.lock();
    if w.running(&ctx.package).is_none() {
        return Err("the package is not running".into());
    }
    let now = w.now;
    if let Err(e) = w.game.look.read_allowed(&ctx.package, now) {
        return no(e);
    }
    w.game.look.start_read(&ctx.package, id, callback, now);
    Ok(vec![Ret::Bool(true), Ret::Nil])
}

pub(super) fn fields<'a>(
    v: &'a NetValue,
    at: &str,
    allowed: &[&str],
) -> Result<BTreeMap<String, &'a NetValue>, String> {
    let NetValue::Table(entries) = v else { return Err(format!("{at}: a table expected")) };
    let mut out = BTreeMap::new();
    for (k, v) in entries {
        let key = match k {
            NetValue::String(b) => String::from_utf8_lossy(b).into_owned(),
            _ => return Err(format!("{at}: fields named by strings expected")),
        };
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{at} has no field {key:?} (its fields: {})", allowed.join(", ")));
        }
        out.insert(key, v);
    }
    Ok(out)
}

pub(super) fn list<'a>(v: &'a NetValue, at: &str, max: usize) -> Result<Vec<&'a NetValue>, String> {
    let NetValue::Table(entries) = v else { return Err(format!("{at}: a list expected")) };
    if entries.len() > max {
        return Err(format!("{at}: {} entries (at most {max})", entries.len()));
    }
    let mut out = vec![None; entries.len()];
    for (k, v) in entries {
        let i = match k {
            NetValue::Number(n) if n.fract() == 0.0 && *n >= 1.0 && *n <= entries.len() as f64 => *n as usize - 1,
            _ => return Err(format!("{at}: a list (keys 1 to n) expected")),
        };
        out[i] = Some(v);
    }
    out.into_iter().collect::<Option<Vec<_>>>().ok_or_else(|| format!("{at}: a list (keys 1 to n) expected"))
}

fn number(v: &NetValue, at: &str) -> Result<f32, String> {
    match v {
        NetValue::Number(n) if n.is_finite() && n.abs() <= f64::from(f32::MAX) => Ok(*n as f32),
        _ => Err(format!("{at}: a finite number expected")),
    }
}

fn colour(v: &NetValue, at: &str) -> Result<u32, String> {
    match v {
        NetValue::Number(n) if n.fract() == 0.0 && (0.0..=f64::from(0xFF_FFFFu32)).contains(n) => Ok(*n as u32),
        _ => Err(format!("{at}: a colour 0xRRGGBB expected")),
    }
}

pub(super) fn string<'a>(v: &'a NetValue, at: &str) -> Result<std::borrow::Cow<'a, str>, String> {
    match v {
        NetValue::String(b) => std::str::from_utf8(b).map(Into::into).map_err(|_| format!("{at}: not UTF-8")),
        _ => Err(format!("{at}: a string expected")),
    }
}

fn finish_of(v: &NetValue, at: &str) -> Result<Finish, String> {
    let f = fields(v, at, &["specular", "eccentricity", "rim"])?;
    let get = |k: &str| {
        let at = format!("{at}.{k}");
        f.get(k).ok_or_else(|| format!("{at}: a number expected")).and_then(|v| number(v, &at))
    };
    Ok(Finish { specular: get("specular")?, eccentricity: get("eccentricity")?, rim: get("rim")? })
}

fn glow_of(v: &NetValue, at: &str) -> Result<Glow, String> {
    let f = fields(v, at, &["colour", "intensity", "always"])?;
    let colour = f.get("colour").map(|v| colour(v, &format!("{at}.colour"))).transpose()?;
    let i = format!("{at}.intensity");
    let intensity = number(f.get("intensity").ok_or_else(|| format!("{i}: a number expected"))?, &i)?;
    let always = match f.get("always") {
        None => false,
        Some(NetValue::Bool(b)) => *b,
        Some(_) => return Err(format!("{at}.always: true or false expected")),
    };
    Ok(Glow { colour, intensity, always })
}

fn part_of(f: &BTreeMap<String, &NetValue>, at: &str) -> Result<Part, String> {
    Ok(Part {
        colour: f.get("colour").map(|v| colour(v, &format!("{at}.colour"))).transpose()?,
        finish: f.get("finish").map(|v| finish_of(v, &format!("{at}.finish"))).transpose()?,
        glow: f.get("glow").map(|v| glow_of(v, &format!("{at}.glow"))).transpose()?,
    })
}

pub(super) fn values_of(f: &BTreeMap<String, &NetValue>) -> Result<Look, String> {
    use ssx_content::shader::look::MAX_PARTS;
    let hook = f.get("hook").map(|v| string(v, "look.hook").map(|s| s.into_owned())).transpose()?;
    let mut parts = Vec::new();
    if let Some(l) = f.get("parts") {
        for (i, p) in list(l, "look.parts", MAX_PARTS)?.into_iter().enumerate() {
            let at = format!("look.parts[{}]", i + 1);
            parts.push(part_of(&fields(p, &at, &["colour", "finish", "glow"])?, &at)?);
        }
    }
    Ok(Look { hook, masks: Vec::new(), parts, whole: part_of(f, "look")? })
}

fn look_of(v: &NetValue) -> Result<Look, String> {
    use ssx_content::shader::look::MAX_MASKS;
    let f = fields(v, "look", &["hook", "masks", "parts", "colour", "finish", "glow"])?;
    let mut masks = Vec::new();
    if let Some(l) = f.get("masks") {
        for (i, m) in list(l, "look.masks", MAX_MASKS)?.into_iter().enumerate() {
            let at = format!("look.masks[{}]", i + 1);
            let mf = fields(m, &at, &["texture", "image"])?;
            let texture = string(mf.get("texture").ok_or_else(|| format!("{at}.texture: an id expected"))?, &at)?;
            let image = string(mf.get("image").ok_or_else(|| format!("{at}.image: an id expected"))?, &at)?;
            masks.push(Mask {
                texture: texture.parse::<ContentId>().map_err(|e| format!("{at}.texture: {e}"))?,
                image: ImageRef::parse(&image).map_err(|e| format!("{at}.image: {e}"))?,
            });
        }
    }
    Ok(Look { masks, ..values_of(&f)? })
}

fn num(v: f32) -> Option<NetValue> {
    Some(NetValue::Number(f64::from(v)))
}

fn part_fields(p: &Part) -> Vec<(&'static str, Option<NetValue>)> {
    let finish = p.finish.map(|f| {
        record(vec![("specular", num(f.specular)), ("eccentricity", num(f.eccentricity)), ("rim", num(f.rim))])
    });
    let glow = p.glow.map(|g| {
        record(vec![
            ("colour", g.colour.map(|c| NetValue::Number(f64::from(c)))),
            ("intensity", num(g.intensity)),
            ("always", Some(NetValue::Bool(g.always))),
        ])
    });
    vec![("colour", p.colour.map(|c| NetValue::Number(f64::from(c)))), ("finish", finish), ("glow", glow)]
}

fn seq(items: Vec<NetValue>) -> NetValue {
    NetValue::Table(items.into_iter().enumerate().map(|(i, v)| (NetValue::Number((i + 1) as f64), v)).collect())
}

fn look_value(l: &Look) -> NetValue {
    let masks = l
        .masks
        .iter()
        .map(|m| {
            record(vec![("texture", Some(text(&m.texture.to_string()))), ("image", Some(text(&m.image.to_string())))])
        })
        .collect();
    let parts = l.parts.iter().map(|p| record(part_fields(p))).collect();
    let mut f = vec![
        ("hook", l.hook.as_deref().map(text)),
        ("masks", (!l.masks.is_empty()).then(|| seq(masks))),
        ("parts", (!l.parts.is_empty()).then(|| seq(parts))),
    ];
    f.extend(part_fields(&l.whole));
    record(f)
}

#[cfg(test)]
mod tests;
