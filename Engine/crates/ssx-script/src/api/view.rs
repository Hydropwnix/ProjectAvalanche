mod handle;
mod options;

pub(super) use handle::METHODS as HANDLE_METHODS;

use mlua::Lua;
use ssx_content::live::LiveId;
use ssx_content::live::view::GeneratedLook;

use super::{ApiError, Args, Ctx, NameKind, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::view::{MAX_DISTANCE, MAX_RENDER_SIDE, ViewSpec};

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const ID: Ty = Ty::Name(NameKind::ContentId);
const OPT_ID: Ty = Ty::Opt(&ID);
const OPT_ITEM: Ty = Ty::Opt(&LIVE);
const LIVE: Ty = Ty::Str { max: 256 };
const SIDE: Ty = Ty::Int { min: 1, max: MAX_RENDER_SIDE as i64 };
const VIEW_STATES: &[&str] = &["loading", "shown", "failed", "closed"];
const IMAGE_STATES: &[&str] = &["loading", "shown", "ready", "failed", "closed", "none"];
const STATE: &[Ty] = &[Ty::Enum(IMAGE_STATES), Ty::Opt(&Ty::Str { max: 1024 })];

macro_rules! view_fields {
    ($($extra:expr),*) => {
        &[
            $($extra,)*
            ("rider", OPT_ID),
            ("suit", OPT_ITEM),
            ("board", OPT_ITEM),
            ("gear", Ty::Opt(&Ty::Value)),
            ("item", OPT_ITEM),
            ("model", OPT_ID),
            ("material", OPT_ID),
            ("object", OPT_ID),
            ("anim", OPT_ID),
            ("hold", Ty::Opt(&Ty::Number { min: 0.0, max: 1.0e5 })),
            ("lighting", OPT_ID),
            ("camera", Ty::Opt(&Ty::Record("ViewCamera"))),
        ]
    };
}

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[
    (
        "ViewCamera",
        &[
            ("yaw", Ty::Opt(&Ty::Number { min: -1.0e6, max: 1.0e6 })),
            ("pitch", Ty::Opt(&Ty::Number { min: -89.0, max: 89.0 })),
            ("distance", Ty::Opt(&Ty::Number { min: 0.0, max: MAX_DISTANCE as f64 })),
            ("target", Ty::Opt(&Ty::Vec3 { max: MAX_DISTANCE as f64 })),
        ],
    ),
    ("ViewOptions", view_fields!()),
    ("RenderOptions", view_fields!(("name", Ty::Str { max: 200 }), ("width", SIDE), ("height", SIDE))),
];

pub static SPECS: &[Spec] = &[
    spec("view.new", &[p("options", Ty::Record("ViewOptions"))], &[Ty::Handle("View")], new),
    spec("image.renderModel", &[p("options", Ty::Record("RenderOptions"))], &[LIVE], render_model),
    spec("image.state", &[p("id", LIVE)], STATE, image_state),
    spec("image.remove", &[p("id", LIVE)], &[Ty::Bool], image_remove),
];

pub(super) fn made_items(ctx: &Ctx) -> Result<Vec<crate::host::game::items::MadeView>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let made = w.game.frame.profile.as_ref().map(|p| p.made.iter().filter(|m| m.id.package() == ctx.package));
    Ok(made.map(|m| m.cloned().collect()).unwrap_or_default())
}

pub(super) fn generated_looks(ctx: &Ctx) -> Result<Vec<GeneratedLook>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let owned = w.game.frame.profile.as_ref().map_or(&[][..], |p| p.generated.as_slice());
    let offers = w.game.frame.front_end.as_ref().filter(|_| !ctx.server).map_or(&[][..], |f| f.items.offers.as_slice());
    Ok(owned.iter().chain(offers).copied().collect())
}

fn new(ctx: &Ctx, lua: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let f = options::fields(&a, 0);
    let items = made_items(ctx)?;
    let generated = generated_looks(ctx)?;
    let made = options::Made { package: &ctx.package, items: &items, generated: &generated };
    let shown = options::shown(f, &made)?.ok_or(options::NOTHING)?;
    let spec = shown.with(options::camera(f)?.unwrap_or_default());
    let n = {
        let host = ctx.host()?;
        let mut w = host.lock();
        let now = w.now;
        match w.game.views.open(&ctx.package, spec, now)? {
            LiveId::View { n, .. } => n,
            other => return Err(format!("{other} is not a view").into()),
        }
    };
    Ok(vec![Ret::Handle(handle::make(lua, ctx, n)?)])
}

fn render_model(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let f = options::fields(&a, 0);
    let name = options::text(f, "name")?.ok_or("no name")?;
    let size = [options::side(f, "width")?, options::side(f, "height")?];
    let items = made_items(ctx)?;
    let generated = generated_looks(ctx)?;
    let made = options::Made { package: &ctx.package, items: &items, generated: &generated };
    let shown = options::shown(f, &made)?.ok_or(options::NOTHING)?;
    let spec: ViewSpec = shown.with(options::camera(f)?.unwrap_or_default());
    let host = ctx.host()?;
    let mut w = host.lock();
    let (now, frame) = (w.now, w.game.frame.views.clone());
    let id = w.game.views.render(&ctx.package, &name, spec, size, now, &frame)?;
    Ok(vec![Ret::Str(id.to_string())])
}

fn live(a: &Args) -> Result<LiveId, ApiError> {
    LiveId::parse(a.str(0).ok_or("no id")?).map_err(|e| ApiError::Refused(e.to_string()))
}

pub(super) fn state_of(ctx: &Ctx, id: &LiveId) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let (state, why) = w.game.views.state(id, &w.game.frame.views);
    let why = why.map(|s| s.chars().take(1024).collect::<String>());
    Ok(vec![Ret::Str(state.to_string()), why.map_or(Ret::Nil, Ret::Str)])
}

fn image_state(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    state_of(ctx, &live(&a)?)
}

fn image_remove(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    match live(&a)? {
        LiveId::Generated { package, name } if package == ctx.package => {
            let host = ctx.host()?;
            let mut w = host.lock();
            let source = ssx_content::runtime::OverrideFrom::Generated { name: name.clone() };
            if w.game.files.overrides.get(&package).is_some_and(|o| o.values().any(|f| *f == source)) {
                return Err(
                    format!("{package}:generated/{name} replaces content now (content.clearOverride first)").into()
                );
            }
            Ok(vec![Ret::Bool(w.game.views.remove_image(&package, &name))])
        }
        other => Err(format!("{other} is not one of this package's generated images").into()),
    }
}
