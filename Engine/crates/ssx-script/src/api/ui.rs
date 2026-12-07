use mlua::{Function, Lua};

use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::ui::{GLOBE_LEVELS, PAD_INPUTS, PAD_KINDS, PackageMenu, parse};
use crate::host::game::{record, text};

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const B: &[Ty] = &[Ty::Bool];
const PAGE: Ty = Ty::Str { max: 64 };

pub static SPECS: &[Spec] = &[
    spec("ui.menu", &[p("spec", Ty::Any)], B, menu),
    spec("ui.open", &[p("page", Ty::Opt(&PAGE))], B, open),
    spec("ui.close", &[], B, close),
    spec("ui.refresh", &[], B, refresh),
    spec("ui.getPad", &[], &[Ty::Record("PadState")], get_pad),
    spec("ui.getGlobe", &[], &[Ty::Opt(&Ty::Enum(GLOBE_LEVELS))], get_globe),
    spec("ui.hideFromMods", &[], B, hide_from_mods),
];

pub const RECORDS: &[(&str, &[(&str, Ty)])] =
    &[("PadState", &[("input", Ty::Enum(PAD_INPUTS)), ("kind", Ty::Enum(PAD_KINDS))])];

fn menu(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let (catalog, actions) = {
        let w = host.lock();
        (w.game.catalog.clone(), w.book.as_ref().is_some_and(|b| b.has_actions(&ctx.package)))
    };
    let mk = |f: &Function| super::meta::callback(lua, f);
    let parsed = parse(&a.value(0), &ctx.package, &catalog, &mk, actions)?;
    let mut w = host.lock();
    if w.running(&ctx.package).is_none() {
        return Err("the package is not running".into());
    }
    let m = PackageMenu { menu: parsed.menu, titled: parsed.titled, calls: parsed.calls, refused: Default::default() };
    let ui = &mut w.game.ui;
    ui.menus.insert(ctx.package.clone(), m);
    ui.changed = true;
    ui.refresh.insert(ctx.package.clone());
    Ok(vec![Ret::Bool(true)])
}

/// PORT(choice): the Enhanced Menus game update: a package with a menu of its own (drawn, on its own keys) leaves the
/// Options > Mods list, its declared settings and controls pages too, until the game restarts.
fn hide_from_mods(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    if w.running(&ctx.package).is_none() {
        return Err("the package is not running".into());
    }
    if w.game.ui.hidden.insert(ctx.package.clone()) {
        w.game.ui.changed = true;
    }
    Ok(vec![Ret::Bool(true)])
}

fn open(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let w = &mut *w;
    let Some(m) = w.game.ui.menus.get(&ctx.package) else { return Ok(vec![Ret::Bool(false)]) };
    let page = match a.str(0) {
        Some(p) => m.menu.page(p).map(|x| x.id.clone()),
        None => m.menu.pages.first().map(|x| x.id.clone()),
    };
    let shown = w.game.frame.ui.shown.as_ref().is_some_and(|(p, _)| *p == ctx.package);
    let Some(page) = page.filter(|_| shown) else { return Ok(vec![Ret::Bool(false)]) };
    let orders = &mut w.game.orders.ui.open;
    orders.retain(|(p, _)| *p != ctx.package);
    orders.push((ctx.package.clone(), page));
    Ok(vec![Ret::Bool(true)])
}

fn close(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let shown = w.game.frame.ui.shown.as_ref().is_some_and(|(p, _)| *p == ctx.package);
    if shown && !w.game.orders.ui.close.contains(&ctx.package) {
        w.game.orders.ui.close.push(ctx.package.clone());
    }
    Ok(vec![Ret::Bool(shown)])
}

fn refresh(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let has = w.game.ui.menus.contains_key(&ctx.package);
    if has {
        w.game.ui.refresh.insert(ctx.package.clone());
    }
    Ok(vec![Ret::Bool(has)])
}

fn get_pad(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let pad = w.game.frame.ui.pad;
    Ok(vec![Ret::Value(record(vec![("input", Some(text(pad.input))), ("kind", Some(text(pad.kind)))]))])
}

fn get_globe(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    Ok(vec![w.game.frame.ui.globe.map_or(Ret::Nil, |g| Ret::Str(g.to_string()))])
}
