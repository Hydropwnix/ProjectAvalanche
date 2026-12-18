use mlua::{AnyUserData, Lua, MetaMethod, RegistryKey, Table, UserData, UserDataFields, UserDataMethods, Value};

use super::{ApiError, Args, Ctx, Ret, STATES, Spec, Ty, WHY, options, p, refused, spec};
use crate::api::Arg;
use crate::host::game::place::Switch;

struct PlacedRef {
    package: String,
    n: u32,
}

impl UserData for PlacedRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field(MetaMethod::Type, "Placed");
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<PlacedRef>().is_ok_and(|o| o.package == this.package && o.n == this.n))
        });
        methods
            .add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("placed: {} #{}", this.package, this.n)));
        methods.add_meta_function(MetaMethod::Index, |lua, (_, key): (AnyUserData, Value)| {
            let Some(m) = lua.app_data_ref::<PlacedMethods>() else { return Ok(Value::Nil) };
            lua.registry_value::<Table>(&m.0)?.raw_get::<Value>(key)
        });
    }
}

struct PlacedMethods(RegistryKey);

const SELF: crate::api::Param = p("self", Ty::Any);
const STATE: &[Ty] = &[Ty::Enum(STATES), Ty::Opt(&Ty::Str { max: 1024 })];
const DONE: &[Ty] = &[Ty::Bool, WHY];

pub(in crate::api) static METHODS: &[Spec] = &[
    spec("Placed:set", &[SELF, p("options", Ty::Record("PlaceChange"))], DONE, set),
    spec("Placed:start", &[SELF], DONE, start),
    spec("Placed:stop", &[SELF], DONE, stop),
    spec("Placed:finish", &[SELF], DONE, finish),
    spec("Placed:remove", &[SELF], &[Ty::Bool], remove),
    spec("Placed:state", &[SELF], STATE, state),
];

pub(super) fn make(lua: &Lua, ctx: &Ctx, n: u32) -> mlua::Result<AnyUserData> {
    if lua.app_data_ref::<PlacedMethods>().is_none() {
        let t = lua.create_table()?;
        for m in METHODS {
            let name = m.name.split_once(':').map_or(m.name, |(_, k)| k);
            t.raw_set(name, super::super::bind(lua, m, ctx, None)?)?;
        }
        t.set_readonly(true);
        lua.set_app_data(PlacedMethods(lua.create_registry_value(t)?));
    }
    lua.create_userdata(PlacedRef { package: ctx.package.clone(), n })
}

fn this(ctx: &Ctx, a: &Args) -> Result<u32, ApiError> {
    let how = "call it on a placement: p:method(…)";
    let Some(Arg::Value(Value::UserData(ud))) = a.fixed.first() else { return Err(how.into()) };
    let r = ud.borrow::<PlacedRef>().map_err(|_| how)?;
    if r.package != ctx.package {
        return Err("the placement is another package's".into());
    }
    Ok(r.n)
}

fn set(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    let f = options::fields(&a, 1);
    let host = ctx.host()?;
    let mut w = host.lock();
    let local = options::local_rider(&w);
    let catalog = w.game.catalog.clone();
    let done =
        w.game.places.get(&ctx.package, n).map(|p| p.spec.clone()).ok_or_else(|| REMOVED.to_string()).and_then(|old| {
            let spec = options::spec(options::kind_of(&old), f, Some(&old), local, &catalog)?;
            w.game.places.set(&ctx.package, n, spec)
        });
    Ok(done_or(done))
}

const REMOVED: &str = "the placement is removed";

fn done_or(r: Result<(), String>) -> Vec<Ret> {
    match r {
        Ok(()) => vec![Ret::Bool(true), Ret::Nil],
        Err(why) => {
            let mut out = refused(&why);
            out[0] = Ret::Bool(false);
            out
        }
    }
}

fn switch(ctx: &Ctx, a: &Args, s: Switch) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, a)?;
    Ok(done_or(ctx.host()?.lock().game.places.switch(&ctx.package, n, s)))
}

fn start(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    switch(ctx, &a, Switch::On)
}

fn stop(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    switch(ctx, &a, Switch::Off)
}

fn finish(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    switch(ctx, &a, Switch::Finish)
}

fn remove(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    Ok(vec![Ret::Bool(ctx.host()?.lock().game.places.remove(&ctx.package, n))])
}

fn state(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let n = this(ctx, &a)?;
    let host = ctx.host()?;
    let w = host.lock();
    let (s, why) = w.game.places.state(&ctx.package, n, &w.game.frame.placed);
    Ok(vec![Ret::Str(s.into()), why.map_or(Ret::Nil, Ret::Str)])
}
