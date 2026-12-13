use mlua::Lua;

use super::place::{WHY, refused};
use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::place::MAX_HINT_BYTES;

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const ID: Ty = Ty::Int { min: 1, max: 1 << 53 };
const HINT_STATES: &[&str] = &["queued", "shown", "closed", "none"];

pub static SPECS: &[Spec] = &[
    spec("hint.popup", &[Param { name: "text", ty: Ty::Str { max: MAX_HINT_BYTES } }], &[Ty::Opt(&ID), WHY], popup),
    spec("hint.state", &[Param { name: "id", ty: ID }], &[Ty::Enum(HINT_STATES)], state),
];

fn popup(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let text = a.str(0).ok_or("no text")?;
    let host = ctx.host()?;
    let mut w = host.lock();
    let riding = w.game.frame.riders.iter().any(|r| r.local.is_some());
    let session = w.local_player.is_some();
    Ok(match w.game.places.hint(&ctx.package, text, riding, session) {
        Ok(id) => vec![Ret::Num(id as f64), Ret::Nil],
        Err(why) => refused(&why),
    })
}

fn state(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = u64::try_from(a.int(0).ok_or("no id")?).map_err(|_| "no hint id")?;
    let host = ctx.host()?;
    let w = host.lock();
    Ok(vec![Ret::Str(w.game.places.hint_state(&ctx.package, id, &w.game.frame.placed).into())])
}
