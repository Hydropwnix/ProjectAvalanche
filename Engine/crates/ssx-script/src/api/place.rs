mod handle;
mod options;
#[cfg(test)]
mod tests;

pub(super) use handle::METHODS as HANDLE_METHODS;

use mlua::Lua;

use super::{ApiError, Args, Ctx, NameKind, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::place::{LIGHT_KINDS, MAX_COORD, MAX_LENGTH, MAX_RADIUS, Switch};

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const fn behind(need: Need, spec: Spec) -> Spec {
    Spec { needs: need, ..spec }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const OPT_ID: Ty = Ty::Opt(&Ty::Name(NameKind::ContentId));
const POINT: Ty = Ty::Opt(&Ty::Vec3 { max: MAX_COORD });
const DEGREES: Ty = Ty::Opt(&Ty::Vec3 { max: 1.0e4 });
const LENGTH: Ty = Ty::Opt(&Ty::Number { min: 0.0, max: MAX_LENGTH });
const UNIT: Ty = Ty::Opt(&Ty::Number { min: 0.0, max: 1.0 });
const INTENSITY: Ty = Ty::Opt(&Ty::Number { min: 0.0, max: 100.0 });
const FLAG: Ty = Ty::Opt(&Ty::Bool);
pub(super) const STATES: &[&str] = &["loading", "shown", "stopped", "finishing", "finished", "failed", "removed"];

pub(super) const FIELDS: &[(&str, Ty, &str)] = &[
    ("particles", OPT_ID, "e"),
    ("effect", Ty::Opt(&Ty::Str { max: 128 }), "e"),
    ("kind", Ty::Opt(&Ty::Enum(LIGHT_KINDS)), "l"),
    ("at", POINT, "elm"),
    ("rider", Ty::Opt(&Ty::Element), "el"),
    ("joint", Ty::Opt(&Ty::Str { max: 64 }), "el"),
    ("object", OPT_ID, "elmo"),
    ("near", POINT, "elo"),
    ("position", POINT, "el"),
    ("rotation", DEGREES, "elm"),
    ("scale", Ty::Opt(&Ty::Number { min: 0.001, max: 1000.0 }), "e"),
    ("size", Ty::Opt(&Ty::Vec3 { max: 1000.0 }), "m"),
    ("colour", Ty::Opt(&Ty::Int { min: 0, max: 0xFF_FF_FF }), "l"),
    ("diffuse", INTENSITY, "l"),
    ("specular", INTENSITY, "l"),
    ("specularOn", FLAG, "l"),
    ("inner", LENGTH, "l"),
    ("outer", LENGTH, "l"),
    ("falloff", Ty::Opt(&Ty::Number { min: 0.05, max: 64.0 }), "l"),
    ("cone", Ty::Opt(&Ty::Number { min: 1.0, max: 179.0 }), "l"),
    ("penumbra", LENGTH, "l"),
    ("dropoff", INTENSITY, "l"),
    ("width", LENGTH, "l"),
    ("height", LENGTH, "l"),
    ("projection", OPT_ID, "l"),
    ("radius", Ty::Opt(&Ty::Number { min: 0.0, max: MAX_RADIUS }), "o"),
    ("ao", UNIT, "mo"),
    ("visible", FLAG, "o"),
    ("start", FLAG, "elm"),
];

macro_rules! record {
    ($kind:literal) => {{
        const N: usize = {
            let mut n = 0;
            let mut i = 0;
            while i < FIELDS.len() {
                if has(FIELDS[i].2, $kind) {
                    n += 1;
                }
                i += 1;
            }
            n
        };
        const R: [(&str, Ty); N] = {
            let mut out = [("", Ty::Nil); N];
            let (mut i, mut k) = (0, 0);
            while i < FIELDS.len() {
                if has(FIELDS[i].2, $kind) {
                    out[k] = (FIELDS[i].0, FIELDS[i].1);
                    k += 1;
                }
                i += 1;
            }
            out
        };
        &R
    }};
}

const fn has(kinds: &str, k: u8) -> bool {
    let b = kinds.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == k {
            return true;
        }
        i += 1;
    }
    false
}

const ALL: [(&str, Ty); FIELDS.len()] = {
    let mut out = [("", Ty::Nil); FIELDS.len()];
    let mut i = 0;
    while i < FIELDS.len() {
        out[i] = (FIELDS[i].0, FIELDS[i].1);
        i += 1;
    }
    out
};

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[
    ("PlaceEffect", record!(b'e')),
    ("PlaceLight", record!(b'l')),
    ("PlaceModel", record!(b'm')),
    ("PlaceLook", record!(b'o')),
    ("PlaceChange", &ALL),
];

pub(super) const WHY: Ty = Ty::Opt(&Ty::Str { max: MAX_REASON });
const MADE: &[Ty] = &[Ty::Opt(&Ty::Handle("Placed")), WHY];
pub(super) const MAX_REASON: usize = 256;

pub static SPECS: &[Spec] = &[
    behind(Need::View, spec("place.effect", &[p("options", Ty::Record("PlaceEffect"))], MADE, effect)),
    behind(Need::View, spec("place.light", &[p("options", Ty::Record("PlaceLight"))], MADE, light)),
    behind(Need::View, spec("place.model", &[p("options", Ty::Record("PlaceModel"))], MADE, model)),
    spec("place.objectLook", &[p("options", Ty::Record("PlaceLook"))], MADE, look),
];

pub(super) fn refused(why: &str) -> Vec<Ret> {
    vec![Ret::Nil, Ret::Str(crate::env::cap(why, MAX_REASON))]
}

fn make(ctx: &Ctx, lua: &Lua, a: &Args, kind: u8) -> Result<Vec<Ret>, ApiError> {
    let f = options::fields(a, 0);
    let made = {
        let host = ctx.host()?;
        let mut w = host.lock();
        let local = options::local_rider(&w);
        let (now, catalog) = (w.now, w.game.catalog.clone());
        options::spec(kind, f, None, local, &catalog).and_then(|spec| {
            let switch = if options::flag(f, "start")?.unwrap_or(true) { Switch::On } else { Switch::Off };
            w.game.places.make(&ctx.package, spec, switch, now)
        })
    };
    Ok(match made {
        Ok(n) => vec![Ret::Handle(handle::make(lua, ctx, n)?), Ret::Nil],
        Err(why) => refused(&why),
    })
}

fn effect(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    make(ctx, lua, &a, b'e')
}

fn light(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    make(ctx, lua, &a, b'l')
}

fn model(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    make(ctx, lua, &a, b'm')
}

fn look(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    make(ctx, lua, &a, b'o')
}
