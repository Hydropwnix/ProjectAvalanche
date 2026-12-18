use mlua::Lua;

use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::book::SettingsBook;
use crate::host::book::actions::{Bound, MAX_INPUT_ID};
use crate::host::game::{record, text};

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const ACTION: Ty = Ty::Str { max: ssx_content::manifest::actions::MAX_ID };
const INPUT_ID: Ty = Ty::Str { max: MAX_INPUT_ID };
const INPUT_NAME: Ty = Ty::Str { max: 64 };

pub static SPECS: &[Spec] = &[
    spec("input.isDown", &[Param { name: "action", ty: ACTION }], &[Ty::Bool], is_down),
    spec("input.getBinding", &[Param { name: "action", ty: ACTION }], &[Ty::Record("ActionBinding")], get_binding),
];

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[(
    "ActionBinding",
    &[
        ("key", Ty::Opt(&INPUT_ID)),
        ("keyName", Ty::Opt(&INPUT_NAME)),
        ("pad", Ty::Opt(&INPUT_ID)),
        ("padName", Ty::Opt(&INPUT_NAME)),
    ],
)];

fn bound(book: Option<&SettingsBook>, package: &str, action: &str) -> Result<Bound, ApiError> {
    let book = book.ok_or("the package declares no actions ([actions] in resource.toml)")?;
    book.binding(package, action).map_err(|e| ApiError::Refused(format!("{}: {e}", ssx_core::text::quoted(action))))
}

fn is_down(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let action = a.str(0).unwrap_or_default();
    let host = ctx.host()?;
    let w = host.lock();
    bound(w.book.as_ref(), &ctx.package, action)?;
    let held = w.game.frame.actions.held.contains(&(ctx.package.clone(), action.to_string()));
    Ok(vec![Ret::Bool(held)])
}

fn get_binding(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let action = a.str(0).unwrap_or_default();
    let host = ctx.host()?;
    let b = bound(host.lock().book.as_ref(), &ctx.package, action)?;
    let pair = |x: Option<(String, String)>| x.map_or((None, None), |(id, name)| (Some(text(&id)), Some(text(&name))));
    let ((key, key_name), (pad, pad_name)) = (pair(b.key), pair(b.pad));
    let v = record(vec![("key", key), ("keyName", key_name), ("pad", pad), ("padName", pad_name)]);
    Ok(vec![Ret::Value(v)])
}
