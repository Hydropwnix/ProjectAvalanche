use mlua::{AnyUserData, Buffer, Lua, MetaMethod, RegistryKey, Table, UserData, UserDataFields};
use mlua::{UserDataMethods, Value};

use super::super::{ApiError, Arg, Args, Ctx, Param, Ret, Spec, Ty};
use super::{B, p, spec};
use crate::host::game::view::MAX_PIXELS_SIDE;

pub(super) const SIDE: Ty = Ty::Int { min: 1, max: MAX_PIXELS_SIDE as i64 };
const LIVE: Ty = Ty::Str { max: 256 };

struct Draft {
    package: String,
    width: u32,
    height: u32,
}

impl UserData for Draft {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field(MetaMethod::Type, "Image");
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("image: {} × {} of {}", this.width, this.height, this.package))
        });
        methods.add_meta_function(MetaMethod::Index, |lua, (_, key): (AnyUserData, Value)| {
            let Some(m) = lua.app_data_ref::<ImageMethods>() else { return Ok(Value::Nil) };
            lua.registry_value::<Table>(&m.0)?.raw_get::<Value>(key)
        });
    }
}

struct ImageMethods(RegistryKey);

const SELF: Param = p("self", Ty::Any);

pub(in crate::api) static METHODS: &[Spec] = &[
    spec("Image:setPixels", &[SELF, p("pixels", Ty::Any)], B, set_pixels),
    spec("Image:publish", &[SELF, p("name", Ty::Str { max: 200 })], &[LIVE], publish),
];

pub(super) fn new(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let side = |i| a.int(i).and_then(|v| u32::try_from(v).ok()).ok_or("no side");
    let (width, height) = (side(0)?, side(1)?);
    let draft = lua.create_buffer_with_capacity(bytes_of(width, height))?;
    if lua.app_data_ref::<ImageMethods>().is_none() {
        let t = lua.create_table()?;
        for m in METHODS {
            let name = m.name.split_once(':').map_or(m.name, |(_, k)| k);
            t.raw_set(name, super::super::bind(lua, m, ctx, None)?)?;
        }
        t.set_readonly(true);
        lua.set_app_data(ImageMethods(lua.create_registry_value(t)?));
    }
    let ud = lua.create_userdata(Draft { package: ctx.package.clone(), width, height })?;
    ud.set_user_value(draft)?;
    Ok(vec![Ret::Handle(ud)])
}

fn bytes_of(width: u32, height: u32) -> usize {
    width as usize * height as usize * 4
}

fn this(ctx: &Ctx, a: &Args) -> Result<(Buffer, u32, u32), ApiError> {
    let how = "call it on an image: img:method(…)";
    let Some(Arg::Value(Value::UserData(ud))) = a.fixed.first() else { return Err(how.into()) };
    let (width, height) = {
        let d = ud.borrow::<Draft>().map_err(|_| how)?;
        if d.package != ctx.package {
            return Err("the image is another package's".into());
        }
        (d.width, d.height)
    };
    Ok((ud.user_value::<Buffer>()?, width, height))
}

fn set_pixels(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let (draft, width, height) = this(ctx, &a)?;
    let want = bytes_of(width, height);
    let src = match a.fixed.get(1) {
        Some(Arg::Value(Value::Buffer(b))) => b.clone(),
        _ => return Err(format!("pixels: a buffer of {want} bytes ({width} × {height} RGBA)").into()),
    };
    if src.len() != want {
        return Err(format!("pixels: {} bytes; {width} × {height} RGBA is {want}", src.len()).into());
    }
    std::io::copy(&mut src.cursor(), &mut draft.cursor()).map_err(|e| format!("pixels: {e}"))?;
    Ok(vec![Ret::Bool(true)])
}

fn publish(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let (draft, width, height) = this(ctx, &a)?;
    let name = a.str(1).ok_or("no name")?;
    let host = ctx.host()?;
    {
        let mut w = host.lock();
        let now = w.now;
        w.game.views.check_publish(&ctx.package, name, [width, height], now)?;
    }
    let rgba = draft.to_vec();
    let mut w = host.lock();
    let now = w.now;
    let id = w.game.views.publish(&ctx.package, name, [width, height], rgba, now)?;
    Ok(vec![Ret::Str(id.to_string())])
}
