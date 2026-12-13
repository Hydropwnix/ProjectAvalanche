mod provider;

use mlua::{Function, Lua};

use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::ui::{GLOBE_LEVELS, PAD_INPUTS, PAD_KINDS, PackageMenu, parse};
use crate::host::game::{record, text};
use crate::value::NetValue;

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
    Spec {
        needs: Need::Player,
        ..spec(
            "ui.provider",
            &[p("name", NAME), p("handlers", Ty::Opt(&Ty::Record("UiProviderHandlers")))],
            OK,
            provider::provider,
        )
    },
    Spec {
        needs: Need::Player,
        ..spec("ui.publish", &[p("name", NAME), p("dp", DP), p("value", Ty::Value)], OK, provider::publish)
    },
    Spec { needs: Need::Player, ..spec("ui.raise", &[p("name", NAME), p("event", EVENT)], OK, provider::raise) },
    spec("ui.hideFromMods", &[], B, hide_from_mods),
];

const NAME: Ty = Ty::Str { max: ssx_content::ui::flow::script::caps::NAME };
const DP: Ty = Ty::Str { max: ssx_content::ui::flow::caps::NAME };
const EVENT: Ty = Ty::Str { max: ssx_content::ui::flow::caps::NAME };
const OK: &[Ty] = &[Ty::Opt(&Ty::Bool), Ty::Opt(&Ty::Str { max: provider::MAX_REASON })];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[
    (
        "PadState",
        &[
            ("input", Ty::Enum(PAD_INPUTS)),
            ("kind", Ty::Enum(PAD_KINDS)),
            ("sticks", Ty::Opt(&Ty::Record("PadSticks"))),
            ("triggers", Ty::Opt(&Ty::Record("PadTriggers"))),
        ],
    ),
    ("PadSticks", &[("left", Ty::Record("StickAxes")), ("right", Ty::Record("StickAxes"))]),
    ("StickAxes", &[("x", AXIS), ("y", AXIS)]),
    ("PadTriggers", &[("left", TRIGGER), ("right", TRIGGER)]),
    (
        "UiProviderHandlers",
        &[
            ("action", Ty::Opt(&Ty::Function)),
            ("activate", Ty::Opt(&Ty::Function)),
            ("deactivate", Ty::Opt(&Ty::Function)),
        ],
    ),
];

const AXIS: Ty = Ty::Number { min: -1.0, max: 1.0 };
const TRIGGER: Ty = Ty::Number { min: 0.0, max: 1.0 };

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
    let mut w = host.lock();
    let pad = w.game.frame.ui.pad;
    let axes = match w.game.frame.pad_axes {
        Some(a) if !ctx.server => {
            w.game.reads.take(&ctx.package, false)?;
            Some(a)
        }
        _ => None,
    };
    let n = |v: f32| Some(NetValue::Number(f64::from(v)));
    let stick = |s: [f32; 2]| record(vec![("x", n(s[0])), ("y", n(s[1]))]);
    let sticks = axes.map(|a| record(vec![("left", Some(stick(a.left))), ("right", Some(stick(a.right)))]));
    let triggers = axes.map(|a| record(vec![("left", n(a.triggers[0])), ("right", n(a.triggers[1]))]));
    Ok(vec![Ret::Value(record(vec![
        ("input", Some(text(pad.input))),
        ("kind", Some(text(pad.kind))),
        ("sticks", sticks),
        ("triggers", triggers),
    ]))])
}

fn get_globe(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    Ok(vec![w.game.frame.ui.globe.map_or(Ret::Nil, |g| Ret::Str(g.to_string()))])
}
