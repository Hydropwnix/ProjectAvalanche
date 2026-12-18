use mlua::{Lua, Value};
use ssx_content::{ContentId, Kind};

use super::server::{client_of, content_id, instance_id};
use super::{ApiError, Arg, Args, Ctx, NameKind, Need, Param, Ret, Sides, Spec, Ty, WORLD};
use crate::host::elements::{ClientId, Creator, ROOT};
use crate::host::outbox::{Body, Recipients};
use crate::host::server::ServerProp;
use crate::host::server::rights::require;
use crate::host::server::world::{
    MAX_BLEND_S, MAX_CAPACITY, MAX_PACKAGES_PER_FIELD, MAX_PRECIPITATION, MAX_PROP_COORD, MAX_PROP_SCALE, MAX_ROTATION,
    MAX_WIND_SPEED, MIN_PROP_SCALE, NewInstance, PROPS_ALL, PROPS_PER_INSTANCE, PROPS_PER_PACKAGE, Placement,
    PropChange, PropPlacement, SceneChange, SceneField, WeatherSet, WorldKind, WorldOrder,
};
use crate::host::world::World;

const fn spec(name: &'static str, params: &'static [Param], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Server, api: 1, params, rest: None, returns: ORDERED, needs: Need::World, call }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const ORDERED: &[Ty] = &[Ty::Bool, Ty::Opt(&Ty::Str { max: 1024 })];
const EL: Ty = Ty::Element;
const ID: Ty = Ty::Opt(&Ty::Name(NameKind::ContentId));
const BLEND: Param = p("blend", Ty::Opt(&Ty::Number { min: 0.0, max: MAX_BLEND_S }));
pub const MODES: &[&str] = &["freeride", "race", "trick", "survive", "death"];

pub static SPECS: &[Spec] = &[
    spec(
        "spawnRider",
        &[
            p("player", EL),
            p("position", Ty::Vec3 { max: WORLD }),
            p("heading", Ty::Opt(&Ty::Number { min: -360.0, max: 360.0 })),
        ],
        spawn_rider,
    ),
    spec("respawnRider", &[p("player", EL)], respawn_rider),
    spec("freezeRider", &[p("player", EL), p("frozen", Ty::Opt(&Ty::Bool))], freeze_rider),
    spec("setRiderCharacter", &[p("player", EL), p("character", Ty::Name(NameKind::ContentId))], set_character),
    Spec {
        rest: Some(Ty::Str { max: 256 }),
        returns: &[Ty::Opt(&Ty::Element), Ty::Opt(&Ty::Str { max: 1024 })],
        ..spec("createInstance", &[p("options", Ty::Opt(&Ty::Record("NewInstance")))], create_instance)
    },
    spec("setPlayerInstance", &[p("player", EL), p("instance", EL)], set_player_instance),
    spec("startCountdown", &[p("instance", EL)], start_countdown),
    spec("setLighting", &[p("instance", EL), p("id", ID), BLEND], set_lighting),
    spec("setSky", &[p("instance", EL), p("id", ID)], set_sky),
    spec("setWeather", &[p("instance", EL), p("weather", Ty::Opt(&Ty::Record("Weather")))], set_weather),
    spec("setPostFx", &[p("instance", EL), p("id", ID), BLEND], set_postfx),
    Spec {
        returns: &[Ty::Opt(&Ty::Element), Ty::Opt(&Ty::Str { max: 1024 })],
        ..spec(
            "createProp",
            &[p("instance", EL), p("object", Ty::Name(NameKind::ContentId)), POSITION, ROTATION, SCALE],
            create_prop,
        )
    },
    spec("moveProp", &[p("prop", EL), POSITION, ROTATION, SCALE], move_prop),
    spec("removeProp", &[p("prop", EL)], remove_prop),
];

const POSITION: Param = p("position", Ty::Vec3 { max: MAX_PROP_COORD });
const ROTATION: Param = p("rotation", Ty::Opt(&Ty::Vec3 { max: 360.0 }));
const SCALE: Param = p("scale", Ty::Opt(&Ty::Number { min: MIN_PROP_SCALE, max: MAX_PROP_SCALE }));

pub const NEW_INSTANCE: &[(&str, Ty)] = &[
    ("mode", Ty::Opt(&Ty::Enum(MODES))),
    ("capacity", Ty::Opt(&Ty::Int { min: 1, max: MAX_CAPACITY })),
    ("gamemode", Ty::Opt(&Ty::Name(NameKind::ContentId))),
];

pub const WEATHER: &[(&str, Ty)] = &[
    ("precipitation", Ty::Opt(&Ty::Number { min: 0.0, max: MAX_PRECIPITATION })),
    ("windSpeed", Ty::Opt(&Ty::Number { min: 0.0, max: MAX_WIND_SPEED })),
    ("windDirection", Ty::Opt(&Ty::Vec3 { max: 1.0 })),
];

const SINGLE: &str = "single player has one instance, the level ridden";

fn number(arg: Option<&Arg>) -> Option<f64> {
    match arg {
        Some(Arg::Num(n)) => Some(*n),
        Some(Arg::Int(n)) => Some(*n as f64),
        _ => None,
    }
}

fn fixed(a: &Args, i: usize) -> Option<&Arg> {
    a.fixed.get(i)
}

fn answer(w: &mut World, package: &str, name: &str, made: Result<WorldKind, String>) -> Result<Vec<Ret>, ApiError> {
    match made {
        Ok(kind) => {
            w.server.orders.world.push(WorldOrder { package: package.to_string(), kind });
            Ok(vec![Ret::Bool(true), Ret::Nil])
        }
        Err(e) => {
            if let Some(p) = w.packages.get(package) {
                p.vm.note(format!("{name}: refused: {e}"));
            }
            Ok(vec![Ret::Bool(false), Ret::Str(e)])
        }
    }
}

fn placed(w: &World, client: ClientId) -> Result<u16, String> {
    let p = w.server.player(client).ok_or("the player left")?;
    p.instance.ok_or_else(|| "the player is in no instance yet".to_string())
}

fn ordered_already(w: &World, client: ClientId, same: fn(&WorldKind) -> Option<ClientId>) -> bool {
    w.server.orders.world.iter().any(|o| same(&o.kind) == Some(client))
}

fn placement(ctx: &Ctx, a: &Args, name: &str, placement: Placement) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let client = client_of(&w, a, 0)?;
    let made = (|| {
        let instance = placed(&w, client)?;
        let progress = w.server.player(client).map_or("", |p| p.progress);
        if !matches!(progress, "loaded" | "ready") {
            return Err(format!("the player's level is not up (its progress is {progress})"));
        }
        let place = |k: &WorldKind| match k {
            WorldKind::Place { client, .. } => Some(*client),
            _ => None,
        };
        if ordered_already(&w, client, place) {
            return Err("the rider has a placement this tick already".into());
        }
        let now = w.now;
        w.server.world.rider(&ctx.package, Some(client), now)?;
        Ok(WorldKind::Place { client, instance, placement })
    })();
    answer(&mut w, &ctx.package, name, made)
}

fn spawn_rider(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let [x, y, z] = a.vec3(1).ok_or("no position")?;
    let heading = number(fixed(&a, 2)).unwrap_or(0.0) as f32;
    placement(ctx, &a, "spawnRider", Placement::At { position: [x as f32, y as f32, z as f32], heading })
}

fn respawn_rider(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    placement(ctx, &a, "respawnRider", Placement::Restart)
}

fn freeze_rider(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let frozen = a.bool(1).unwrap_or(true);
    let host = ctx.host()?;
    let mut w = host.lock();
    let client = client_of(&w, &a, 0)?;
    let made = (|| {
        let instance = placed(&w, client)?;
        let same = |k: &WorldKind| match k {
            WorldKind::Freeze { client, .. } => Some(*client),
            _ => None,
        };
        if ordered_already(&w, client, same) {
            return Err("the rider has a freeze order this tick already".into());
        }
        let now = w.now;
        w.server.world.rider(&ctx.package, None, now)?;
        Ok(WorldKind::Freeze { client, instance, frozen })
    })();
    answer(&mut w, &ctx.package, "freezeRider", made)
}

fn set_character(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let character = content_id(&a, 1, Kind::Character)?;
    let host = ctx.host()?;
    let mut w = host.lock();
    let client = client_of(&w, &a, 0)?;
    let made = (|| {
        let instance = placed(&w, client)?;
        if !w.game.catalog.ids.contains_key(&character) {
            return Err(format!("{character}: the session's content has no such rider"));
        }
        let same = |k: &WorldKind| match k {
            WorldKind::Character { client, .. } => Some(*client),
            _ => None,
        };
        if ordered_already(&w, client, same) {
            return Err("the rider has a character order this tick already".into());
        }
        let now = w.now;
        w.server.world.rider(&ctx.package, None, now)?;
        Ok(WorldKind::Character { client, instance, character })
    })();
    answer(&mut w, &ctx.package, "setRiderCharacter", made)
}

fn create_instance(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let mode = match a.field(0, "mode") {
        Some(Arg::Str(m)) => m.clone(),
        _ => "freeride".to_string(),
    };
    let capacity = match a.field(0, "capacity") {
        Some(Arg::Int(n)) => Some(u16::try_from(*n).map_err(|_| "a capacity beyond 16 bits")?),
        _ => None,
    };
    let gamemode = match a.field(0, "gamemode") {
        Some(Arg::Str(g)) => Some(g.clone()),
        _ => None,
    };
    let mut levels = Vec::with_capacity(a.rest.len());
    for v in &a.rest {
        let Value::String(s) = v else { return Err("a level is a drop's name or a map's id".into()) };
        levels.push(s.to_str().map_err(|_| "a level's name that is not UTF-8")?.to_string());
    }
    let host = ctx.host()?;
    let mut w = host.lock();
    let made = (|| {
        require(&mut w, &ctx.package, "function.createInstance")?;
        if w.server.single {
            return Err(SINGLE.into());
        }
        if levels.is_empty() || levels.len() > MAX_ROTATION {
            return Err(format!("{} levels: 1 to {MAX_ROTATION} (a drop's name or a map's id each)", levels.len()));
        }
        if mode == "freeride" && levels.len() > 1 {
            return Err("a freeride rides one level".into());
        }
        if let Some(g) = &gamemode {
            let id = g.parse::<ContentId>().map_err(|e| e.to_string())?;
            if id.kind() != Kind::Gamemode || !w.game.catalog.ids.contains_key(&id) {
                return Err(format!("{g}: the session's content has no such gamemode"));
            }
        }
        let top = w.server.instances.keys().chain(w.server.world.made.keys()).max().copied().unwrap_or(0);
        let id = top.checked_add(1).ok_or("no instance id is free")?;
        let now = w.now;
        w.server.world.create(&ctx.package, id, now)?;
        Ok(NewInstance { id, mode, levels, capacity, gamemode })
    })();
    let order = match made {
        Ok(o) => o,
        Err(e) => {
            if let Some(p) = w.packages.get(&ctx.package) {
                p.vm.note(format!("createInstance: refused: {e}"));
            }
            return Ok(vec![Ret::Nil, Ret::Str(e)]);
        }
    };
    let depth = host.limits.tree_depth;
    let e = w.tree.create("instance", ROOT, Creator::Session, None, false, depth)?;
    let name = order.id.to_string();
    w.tree.set_name(e, &name);
    w.server.instances.insert(order.id, e);
    let body = Body::Created { element: e, kind: "instance".into(), name, parent: ROOT };
    crate::host::ops::replicate(&mut w, crate::host::Side::Server, None, Recipients::All, body);
    w.server.orders.world.push(WorldOrder { package: ctx.package.clone(), kind: WorldKind::Create(order) });
    Ok(vec![Ret::Element(e), Ret::Nil])
}

fn set_player_instance(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let client = client_of(&w, &a, 0)?;
    let to = instance_id(&w, &a, 1)?;
    let made = (|| {
        if w.server.single {
            return Err(SINGLE.into());
        }
        let from = placed(&w, client)?;
        if from == to {
            return Err(format!("the player is in instance {to} already"));
        }
        let now = w.now;
        w.server.world.moving(&ctx.package, client, now)?;
        Ok(WorldKind::Move { client, to })
    })();
    answer(&mut w, &ctx.package, "setPlayerInstance", made)
}

fn start_countdown(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let instance = instance_id(&w, &a, 0)?;
    let made = (|| {
        let i = w.server.instance(instance).ok_or("the instance is not made yet")?;
        if i.mode == "freeride" {
            return Err("a freeride has no rounds".into());
        }
        if !w.server.single && !matches!(i.state, "lobby" | "loading") {
            return Err(format!("the round is past its lobby and loading (the instance is in its {})", i.state));
        }
        let round = i.round;
        if w.server
            .orders
            .world
            .iter()
            .any(|o| matches!(o.kind, WorldKind::Countdown { instance: x, .. } if x == instance))
        {
            return Err("the instance's countdown is ordered this tick already".into());
        }
        let now = w.now;
        w.server.world.rider(&ctx.package, None, now)?;
        Ok(WorldKind::Countdown { instance, round })
    })();
    answer(&mut w, &ctx.package, "startCountdown", made)
}

fn scene(
    ctx: &Ctx,
    a: &Args,
    name: &str,
    change: impl FnOnce(&World) -> Result<SceneChange, String>,
) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let instance = instance_id(&w, a, 0)?;
    let made = (|| {
        let i = w.server.instance(instance).ok_or("the instance is not made yet")?;
        let change = change(&w)?;
        let field = change.field();
        if !matches!(change, SceneChange::Clear { .. }) {
            let mut others: std::collections::BTreeSet<&str> =
                i.scene.iter().filter(|(f, p)| *f == field && *p != ctx.package).map(|(_, p)| p.as_str()).collect();
            for o in &w.server.orders.world {
                if let WorldKind::Scene { instance: x, change: c } = &o.kind
                    && *x == instance
                    && c.field() == field
                    && o.package != ctx.package
                {
                    match c {
                        SceneChange::Clear { .. } => others.remove(o.package.as_str()),
                        _ => others.insert(o.package.as_str()),
                    };
                }
            }
            if others.len() >= MAX_PACKAGES_PER_FIELD {
                return Err(format!(
                    "the {} of instance {instance} holds {} other packages' entries (at most {MAX_PACKAGES_PER_FIELD})",
                    field.name(),
                    others.len()
                ));
            }
        }
        let now = w.now;
        w.server.world.scene(&ctx.package, instance, now)?;
        Ok(WorldKind::Scene { instance, change })
    })();
    answer(&mut w, &ctx.package, name, made)
}

fn scene_id(w: &World, a: &Args, kind: Kind, disc_only: bool) -> Result<Option<ContentId>, String> {
    let Some(text) = a.str(1) else { return Ok(None) };
    let id = text.parse::<ContentId>().map_err(|e| e.to_string())?;
    if id.kind() != kind {
        return Err(format!("{id} is not a {kind} id"));
    }
    if disc_only && id.namespace() != ssx_content::BASE_NAMESPACE {
        return Err(format!(
            "{id}: a {kind} preset of the disc by id (`ssx:{kind}/<name>`; a package changes one by its override or patch)"
        ));
    }
    if !w.game.catalog.ids.contains_key(&id) {
        return Err(format!("{id}: the session's content has no such {kind}"));
    }
    Ok(Some(id))
}

fn blend_of(a: &Args) -> f32 {
    number(fixed(a, 2)).unwrap_or(0.0) as f32
}

fn set_lighting(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let blend = blend_of(&a);
    scene(ctx, &a, "setLighting", |w| {
        Ok(match scene_id(w, &a, Kind::Lighting, true)? {
            Some(id) => SceneChange::Lighting { id, blend },
            None => SceneChange::Clear { field: SceneField::Lighting, blend },
        })
    })
}

fn set_sky(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    scene(ctx, &a, "setSky", |w| {
        Ok(match scene_id(w, &a, Kind::Sky, false)? {
            Some(id) => SceneChange::Sky { id },
            None => SceneChange::Clear { field: SceneField::Sky, blend: 0.0 },
        })
    })
}

fn set_postfx(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let blend = blend_of(&a);
    scene(ctx, &a, "setPostFx", |w| {
        Ok(match scene_id(w, &a, Kind::Postfx, true)? {
            Some(id) => SceneChange::PostFx { id, blend },
            None => SceneChange::Clear { field: SceneField::PostFx, blend },
        })
    })
}

fn set_weather(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    scene(ctx, &a, "setWeather", |_| {
        if a.fixed.get(1).is_none_or(|v| matches!(v, Arg::Nil)) {
            return Ok(SceneChange::Clear { field: SceneField::Weather, blend: 0.0 });
        }
        let direction = match a.field(1, "windDirection") {
            Some(Arg::Vec3(d)) => {
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if len.is_nan() || len <= 1e-6 {
                    return Err("the wind direction is no direction (its length is 0)".into());
                }
                Some([(d[0] / len) as f32, (d[1] / len) as f32, (d[2] / len) as f32])
            }
            _ => None,
        };
        let w = WeatherSet {
            precipitation: number(a.field(1, "precipitation")).map(|x| x as f32),
            wind_speed: number(a.field(1, "windSpeed")).map(|x| x as f32),
            wind_direction: direction,
        };
        if w == WeatherSet::default() {
            return Err("the weather names no channel (precipitation, windSpeed, windDirection)".into());
        }
        Ok(SceneChange::Weather(w))
    })
}

fn prop_placement(a: &Args, at: usize) -> Result<PropPlacement, String> {
    let position = a.vec3(at).ok_or("no position")?;
    let degrees = a.vec3(at + 1).unwrap_or([0.0; 3]);
    let scale = number(fixed(a, at + 2)).unwrap_or(1.0);
    let placement = PropPlacement::of(position, degrees, scale);
    if !placement.rotation.iter().all(|c| c.is_finite()) {
        return Err("the rotation is not finite".into());
    }
    Ok(placement)
}

fn create_prop(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let object = content_id(&a, 1, Kind::Object)?;
    let host = ctx.host()?;
    let limits = host.limits;
    let mut w = host.lock();
    let instance = instance_id(&w, &a, 0)?;
    let made = (|| {
        w.server.instance(instance).ok_or("the instance is not made yet")?;
        if !w.game.catalog.ids.contains_key(&object) {
            return Err(format!("{object}: the session's content has no such object"));
        }
        let placement = prop_placement(&a, 2)?;
        let p = w.running(&ctx.package).ok_or("the package is not running")?;
        if p.elements >= limits.package.elements {
            return Err(format!("the package has {} elements (at most {})", p.elements, limits.package.elements));
        }
        let props = &w.server.props;
        let mine = props.values().filter(|p| p.package == ctx.package).count();
        if mine >= PROPS_PER_PACKAGE {
            return Err(format!("the package has {mine} props (at most {PROPS_PER_PACKAGE})"));
        }
        let here = props.values().filter(|p| p.instance == instance).count();
        if here >= PROPS_PER_INSTANCE {
            return Err(format!("instance {instance} has {here} props (at most {PROPS_PER_INSTANCE})"));
        }
        if props.len() >= PROPS_ALL {
            return Err(format!("the packages have {} props (at most {PROPS_ALL})", props.len()));
        }
        let now = w.now;
        w.server.world.prop(&ctx.package, now)?;
        Ok(placement)
    })();
    let placement = match made {
        Ok(p) => p,
        Err(e) => {
            if let Some(p) = w.packages.get(&ctx.package) {
                p.vm.note(format!("createProp: refused: {e}"));
            }
            return Ok(vec![Ret::Nil, Ret::Str(e)]);
        }
    };
    let creator = Creator::Package(ctx.package.clone());
    let e = w.tree.create("prop", ctx.root, creator, None, false, limits.tree_depth)?;
    if let Some(p) = w.packages.get_mut(&ctx.package) {
        p.elements += 1;
    }
    let body = Body::Created { element: e, kind: "prop".into(), name: String::new(), parent: ctx.root };
    crate::host::ops::replicate(&mut w, crate::host::Side::Server, Some(&ctx.package), Recipients::All, body);
    w.server.props.insert(e, ServerProp { package: ctx.package.clone(), instance, applied: false });
    let kind = WorldKind::Prop { instance, prop: e, change: PropChange::Create { object, placement } };
    w.server.orders.world.push(WorldOrder { package: ctx.package.clone(), kind });
    Ok(vec![Ret::Element(e), Ret::Nil])
}

fn own_prop(w: &World, package: &str, a: &Args) -> Result<(crate::value::ElementId, u16), String> {
    let e = a.element(0).ok_or("a prop expected")?;
    let p = w.server.props.get(&e).ok_or_else(|| format!("element {e} is not a prop"))?;
    if p.package != package {
        return Err(format!("prop {e} is another package's"));
    }
    Ok((e, p.instance))
}

fn move_prop(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    let made = (|| {
        let (prop, instance) = own_prop(&w, &ctx.package, &a)?;
        let placement = prop_placement(&a, 1)?;
        let moved =
            |k: &WorldKind| matches!(k, WorldKind::Prop { prop: p, change: PropChange::Move { .. }, .. } if *p == prop);
        if w.server.orders.world.iter().any(|o| moved(&o.kind)) {
            return Err("the prop has a move this tick already".into());
        }
        let now = w.now;
        w.server.world.prop(&ctx.package, now)?;
        Ok(WorldKind::Prop { instance, prop, change: PropChange::Move { placement } })
    })();
    answer(&mut w, &ctx.package, "moveProp", made)
}

fn remove_prop(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    match own_prop(&w, &ctx.package, &a) {
        Ok((prop, _)) => {
            crate::host::ops::destroy(&mut w, crate::host::Side::Server, prop);
            Ok(vec![Ret::Bool(true), Ret::Nil])
        }
        Err(e) => answer(&mut w, &ctx.package, "removeProp", Err(e)),
    }
}
