use mlua::{AnyUserData, Lua, MetaMethod, RegistryKey, Table, UserData, UserDataFields, UserDataMethods, Value};
use ssx_content::live::LiveId;

use super::{ApiError, Args, Ctx, LIVE, Ret, Spec, Ty, VIEW_STATES, options, p, spec};
use crate::api::Arg;
use crate::host::game::view::ViewSpec;

struct ViewRef {
    package: String,
    n: u32,
}

impl UserData for ViewRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field(MetaMethod::Type, "View");
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<ViewRef>().is_ok_and(|o| o.package == this.package && o.n == this.n))
        });
        methods
            .add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("view: {}:view/{}", this.package, this.n)));
        methods.add_meta_function(MetaMethod::Index, |lua, (_, key): (AnyUserData, Value)| {
            let Some(m) = lua.app_data_ref::<ViewMethods>() else { return Ok(Value::Nil) };
            lua.registry_value::<Table>(&m.0)?.raw_get::<Value>(key)
        });
    }
}

struct ViewMethods(RegistryKey);

const SELF: crate::api::Param = p("self", Ty::Any);

pub(in crate::api) static METHODS: &[Spec] = &[
    spec("View:set", &[SELF, p("options", Ty::Record("ViewOptions"))], &[Ty::Bool], set),
    spec("View:close", &[SELF], &[Ty::Bool], close),
    spec("View:image", &[SELF], &[LIVE], image),
    spec("View:state", &[SELF], &[Ty::Enum(VIEW_STATES), Ty::Opt(&Ty::Str { max: 1024 })], state),
];

pub(super) fn make(lua: &Lua, ctx: &Ctx, n: u32) -> mlua::Result<AnyUserData> {
    if lua.app_data_ref::<ViewMethods>().is_none() {
        let t = lua.create_table()?;
        for m in METHODS {
            let name = m.name.split_once(':').map_or(m.name, |(_, k)| k);
            t.raw_set(name, super::super::bind(lua, m, ctx, None)?)?;
        }
        t.set_readonly(true);
        lua.set_app_data(ViewMethods(lua.create_registry_value(t)?));
    }
    lua.create_userdata(ViewRef { package: ctx.package.clone(), n })
}

fn this(ctx: &Ctx, a: &Args) -> Result<u32, ApiError> {
    let how = "call it on a view: v:method(…)";
    let Some(Arg::Value(Value::UserData(ud))) = a.fixed.first() else { return Err(how.into()) };
    let r = ud.borrow::<ViewRef>().map_err(|_| how)?;
    if r.package != ctx.package {
        return Err("the view is another package's".into());
    }
    Ok(r.n)
}

fn set(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    let f = options::fields(&a, 1);
    let items = super::made_items(ctx)?;
    let generated = super::generated_looks(ctx)?;
    let made = options::Made { package: &ctx.package, items: &items, generated: &generated };
    let (shown, camera) = (options::shown(f, &made)?, options::camera(f)?);
    let host = ctx.host()?;
    let mut w = host.lock();
    let old = w.game.views.spec(&ctx.package, n).ok_or("the view is closed")?.clone();
    let spec = match shown {
        Some(s) => s.with(camera.unwrap_or(old.orbit)),
        None => ViewSpec { orbit: camera.ok_or("nothing to set")?, ..old },
    };
    w.game.views.set(&ctx.package, n, spec)?;
    Ok(vec![Ret::Bool(true)])
}

fn close(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    Ok(vec![Ret::Bool(ctx.host()?.lock().game.views.close(&ctx.package, n))])
}

fn image(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    Ok(vec![Ret::Str(LiveId::view(&ctx.package, n).map_err(|e| e.to_string())?.to_string())])
}

fn state(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    super::state_of(ctx, &LiveId::view(&ctx.package, n).map_err(|e| e.to_string())?)
}
