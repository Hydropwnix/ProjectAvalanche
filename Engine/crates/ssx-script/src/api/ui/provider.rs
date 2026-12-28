use mlua::Lua;

use super::super::{ApiError, Arg, Args, Ctx, Ret};
use crate::host::game::ui::provider::Handlers;
use crate::value::ValueLimits;

pub(super) const MAX_REASON: usize = 256;

fn answer(r: Result<(), String>) -> Vec<Ret> {
    match r {
        Ok(()) => vec![Ret::Bool(true), Ret::Nil],
        Err(why) => vec![Ret::Nil, Ret::Str(crate::env::cap(&why, MAX_REASON))],
    }
}

pub(super) fn provider(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let name = a.str(0).ok_or("no name")?.to_string();
    let callback = |field: &str| -> Result<_, ApiError> {
        match a.field(1, field) {
            Some(Arg::Func(f)) => Ok(Some(super::super::meta::callback(lua, f)?)),
            _ => Ok(None),
        }
    };
    let handlers =
        Handlers { action: callback("action")?, activate: callback("activate")?, deactivate: callback("deactivate")? };
    let host = ctx.host()?;
    let mut guard = host.lock();
    if guard.running(&ctx.package).is_none() {
        return Err("the package is not running".into());
    }
    let g = &mut guard.game;
    let catalog = g.catalog.clone();
    Ok(answer(g.ui.providers.register(&ctx.package, &name, handlers, &catalog, &mut g.orders.ui.providers)))
}

// PORT(choice): a data object's value is copied as a remote event's (`ValueLimits::REMOTE`: 64 KiB, strings of 64 KiB,
// nested 16 deep) without elements, the movie bridge's caps on one call (`ssx_gfx::avm1::bridge::caps`); the console's
// providers are the game's C++.
const VALUE_LIMITS: ValueLimits = ValueLimits { elements: false, ..ValueLimits::REMOTE };

pub(super) fn publish(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let name = a.str(0).ok_or("no name")?.to_string();
    let dp = a.str(1).ok_or("no data object")?.to_string();
    let value = match super::super::copy(&a.value(2), &VALUE_LIMITS) {
        Ok(v) => v,
        Err(why) => return Ok(answer(Err(why))),
    };
    let host = ctx.host()?;
    let mut guard = host.lock();
    let g = &mut guard.game;
    let catalog = g.catalog.clone();
    Ok(answer(g.ui.providers.publish(&ctx.package, (&name, &dp), value, &catalog, &mut g.orders.ui.providers)))
}

pub(super) fn raise(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let name = a.str(0).ok_or("no name")?.to_string();
    let event = a.str(1).ok_or("no event")?.to_string();
    let host = ctx.host()?;
    let mut guard = host.lock();
    let g = &mut guard.game;
    let active = std::mem::take(&mut g.frame.ui.providers.active);
    let r = g.ui.providers.raise(&ctx.package, (&name, &event), &active, &mut g.orders.ui.providers);
    g.frame.ui.providers.active = active;
    Ok(answer(r))
}
