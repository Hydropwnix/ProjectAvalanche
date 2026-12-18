use mlua::Lua;

use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::reads::{HUD_OBJECTS as OBJECTS, HudView, Tier, tier};

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const NAME: Ty = Ty::Str { max: 64 };

pub static SPECS: &[Spec] = &[
    spec("hud.getValue", &[Param { name: "name", ty: NAME }], &[Ty::Value], get_value),
    spec("hud.getObject", &[Param { name: "name", ty: Ty::Enum(OBJECTS) }], &[Ty::Opt(&Ty::Value)], get_object),
];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[];

fn hud(ctx: &Ctx) -> Result<Option<std::sync::Arc<HudView>>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    w.game.reads.take(&ctx.package, true)?;
    Ok(w.game.frame.hud.clone())
}

pub(crate) fn readable(ctx: &Ctx, name: &str) -> Result<(), String> {
    match tier(name) {
        Tier::Hud => Ok(()),
        Tier::FrontEnd if !ctx.server => Ok(()),
        Tier::FrontEnd => Err(format!("{name}: a server's resource reads the HUD's values alone")),
        Tier::Never => Err(format!("{name}: not readable (a player's text, the account or another player's)")),
    }
}

fn get_value(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let name = a.str(0).ok_or("no name")?;
    readable(ctx, name).map_err(ApiError::Refused)?;
    let host = ctx.host()?;
    let (view, id) = {
        let mut w = host.lock();
        w.game.reads.take(&ctx.package, true)?;
        let Some(view) = w.game.frame.hud.clone() else { return Ok(vec![Ret::Nil]) };
        let id = w.game.reads.id_of(view.names, name);
        (view, id)
    };
    let Some(id) = id else {
        return Err(ApiError::Refused(format!("{name:?} is not a value of the game's table")));
    };
    Ok(vec![view.values.get(&id).map_or(Ret::Nil, |v| Ret::Value(v.clone()))])
}

fn get_object(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let name = a.str(0).ok_or("no name")?;
    let Some(view) = hud(ctx)? else { return Ok(vec![Ret::Nil]) };
    Ok(vec![view.objects.get(name).map_or(Ret::Nil, |v| Ret::Value(v.clone()))])
}
