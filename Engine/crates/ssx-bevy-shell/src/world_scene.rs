use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};

use bevy::prelude::*;
use ssx_net_proto::scene::{SceneField, SceneValue, SceneView, WeatherValues};
use ssx_physics::weather::Channel;

use ssx_bevy_render::lighting::GameLighting;
use ssx_bevy_render::post::cube::{FrameCube, RuntimeCube};
use ssx_bevy_render::post::layers::PostFxLayers;
use ssx_bevy_world::ride::Ride;

#[derive(Resource, Default)]
pub struct SceneTarget(pub Option<SceneView>);

pub fn register(app: &mut App) {
    app.init_resource::<SceneTarget>().init_resource::<SceneApplied>();
    app.add_systems(Update, apply);
}

enum Loaded {
    Lighting {
        key: u32,
        preset: Box<ssx_assets::track_lighting::LightingPreset>,
    },
    PostFx {
        name: String,
        layer: u32,
        state: Box<ssx_assets::postfx_state::PostFxState>,
        cube: Option<Box<RuntimeCube>>,
    },
    Sky {
        load: Box<ssx_bevy_render::sky::SkyLoad>,
        level: std::sync::Arc<ssx_assets::content::level::LevelPackages>,
    },
}

struct Pending {
    value: SceneValue,
    rx: Mutex<Receiver<Result<Loaded, String>>>,
}

#[derive(Resource, Default)]
pub struct SceneApplied {
    fields: [Option<SceneValue>; 4],
    lighting: Option<u32>,
    postfx: Option<String>,
    weather: [Option<u32>; 3],
    sky_base: Option<std::sync::Arc<ssx_assets::content::level::LevelPackages>>,
    load: Option<Pending>,
    no_weather_said: bool,
}

type Applied<'w> = (
    Option<ResMut<'w, GameLighting>>,
    Option<ResMut<'w, Ride>>,
    Option<ResMut<'w, PostFxLayers>>,
    Option<ResMut<'w, FrameCube>>,
);

pub fn apply(
    target: Res<SceneTarget>,
    (lighting, ride, layers, mut cube): Applied,
    mut state: ResMut<SceneApplied>,
    mut commands: Commands,
) {
    let (Some(mut lighting), Some(mut ride)) = (lighting, ride) else {
        *state = SceneApplied::default();
        return;
    };
    if lighting.is_added() || ride.is_added() {
        *state = SceneApplied::default();
    }
    if let Some(p) = state.load.as_ref() {
        let got = p.rx.lock().ok().and_then(|rx| rx.try_recv().ok());
        let Some(got) = got else { return };
        let Some(p) = state.load.take() else { return };
        let field = p.value.field();
        match got {
            Ok(loaded) => {
                let l = lighting.bypass_change_detection();
                let level = Level { ride: &mut ride, layers, cube: cube.as_deref_mut() };
                put(&mut state, l, level, (p.value, loaded), &mut commands);
            }
            Err(why) => {
                warn!("scene: {} {} is not shown: {why}", field.name(), value_text(&p.value));
                state.fields[field as usize] = Some(p.value);
            }
        }
        return;
    }
    let view = target.0.as_ref();
    for field in SceneField::ALL {
        let want = view.and_then(|v| v.get(field)).cloned();
        if want == state.fields[field as usize] {
            continue;
        }
        let blend = view.map_or(0.0, |v| v.blend(field));
        match want {
            None => take_back(&mut state, lighting.bypass_change_detection(), &mut ride, field, blend, &mut commands),
            Some(SceneValue::Weather(_)) if ride.session.controllers.is_none() => {
                if !std::mem::replace(&mut state.no_weather_said, true) {
                    info!("scene: weather: waits for the level's weather manager");
                }
                continue;
            }
            Some(SceneValue::Weather(w)) => weather(&mut state, &mut ride, Some(w)),
            Some(value) => {
                let stacks = cube.as_deref().map(FrameCube::stacks);
                start_load(&mut state, &lighting, &ride, (layers.as_deref(), stacks), value);
            }
        }
        return;
    }
}

fn value_text(v: &SceneValue) -> String {
    match v {
        SceneValue::Lighting { id, .. } | SceneValue::Sky { id } | SceneValue::PostFx { id, .. } => {
            ssx_core::text::shown(id).to_string()
        }
        SceneValue::Weather(w) => format!("{w:?}"),
    }
}

fn disc_name(id: &str, kind: ssx_content::Kind) -> Result<String, String> {
    let id: ssx_content::ContentId = id.parse().map_err(|e: ssx_content::IdError| e.to_string())?;
    if id.kind() != kind || id.namespace() != ssx_content::BASE_NAMESPACE {
        return Err(format!("{id} is not a {kind} preset of the disc"));
    }
    Ok(id.path().to_string())
}

fn start_load(
    state: &mut SceneApplied,
    lighting: &GameLighting,
    ride: &Ride,
    (layers, stacks): (Option<&PostFxLayers>, Option<std::sync::Arc<Vec<ssx_assets::postfx::ColourStack>>>),
    value: SceneValue,
) {
    let root = ride.big_root().to_path_buf();
    let (tx, rx) = channel();
    let job: Box<dyn FnOnce() -> Result<Loaded, String> + Send> = match &value {
        SceneValue::Lighting { id, .. } => {
            let id = id.clone();
            Box::new(move || {
                let parsed: ssx_content::ContentId = id.parse().map_err(|e: ssx_content::IdError| e.to_string())?;
                let preset =
                    ssx_assets::content::GameContent::of(&root).map_lighting(&parsed).map_err(|e| format!("{e:#}"))?;
                let key = ssx_bevy_render::lighting::preset_key(&preset.name);
                Ok(Loaded::Lighting { key, preset: Box::new(preset) })
            })
        }
        SceneValue::PostFx { id, .. } => {
            let name = match disc_name(id, ssx_content::Kind::Postfx) {
                Ok(n) => n,
                Err(why) => {
                    warn!("scene: post-FX is not shown: {why}");
                    state.fields[SceneField::PostFx as usize] = Some(value);
                    return;
                }
            };
            let list = layers.map(|l| l.scene.layers.clone()).unwrap_or_default();
            Box::new(move || {
                let presets = ssx_assets::postfx::LevelPresets::load(&root, std::slice::from_ref(&name))
                    .map_err(|e| format!("{e:#}"))?;
                let scene = ssx_assets::postfx_state::PostFxScene::of(&presets);
                if scene.layers != list {
                    return Err("the preset's layer list is not the level's".into());
                }
                let (layer, s) = scene.presets.get(&name).cloned().ok_or("the preset did not load")?;
                let layer = layer.ok_or("the preset names no layer of the list")?;
                let cube = match stacks {
                    Some(stacks) => {
                        let built =
                            ssx_assets::postfx::load_presets(&root, &[name.as_str()]).map_err(|e| format!("{e:#}"))?;
                        let (preset, build) =
                            built.into_iter().next().ok_or("the preset's colour cube did not build")?;
                        let c = RuntimeCube::build(&stacks, &name, &preset, &build).map_err(|e| format!("{e:#}"))?;
                        Some(Box::new(c))
                    }
                    None => None,
                };
                Ok(Loaded::PostFx { name, layer, state: Box::new(s), cube })
            })
        }
        SceneValue::Sky { id } => {
            let sky = match id.parse::<ssx_content::ContentId>() {
                Ok(s) if s.kind() == ssx_content::Kind::Sky => s,
                _ => {
                    warn!("scene: sky {} is not a sky id", ssx_core::text::shown(id));
                    state.fields[SceneField::Sky as usize] = Some(value);
                    return;
                }
            };
            state.sky_base.get_or_insert_with(|| lighting.level.clone());
            let mut l = lighting.clone();
            Box::new(move || {
                let mut preset = l.preset.clone();
                preset.sky = Some(sky);
                l.level = ssx_assets::content::GameContent::of(&root).level_packages(&l.track, &preset);
                let load = ssx_bevy_render::sky::load(&l, &root).map_err(|e| format!("{e:#}"))?;
                Ok(Loaded::Sky { load: Box::new(load), level: l.level })
            })
        }
        SceneValue::Weather(_) => return,
    };
    std::thread::spawn(move || {
        let _ = tx.send(job());
    });
    state.load = Some(Pending { value, rx: Mutex::new(rx) });
}

struct Level<'a, 'w> {
    ride: &'a mut Ride,
    layers: Option<ResMut<'w, PostFxLayers>>,
    cube: Option<&'a mut FrameCube>,
}

fn put(
    state: &mut SceneApplied,
    lighting: &mut GameLighting,
    level: Level<'_, '_>,
    (value, loaded): (SceneValue, Loaded),
    commands: &mut Commands,
) {
    let Level { ride, layers, cube } = level;
    let field = value.field();
    match loaded {
        Loaded::Lighting { key, preset } => {
            let blend = value.blend();
            lighting.presets.insert(key, *preset);
            let GameLighting { service, presets, .. } = lighting;
            let handle = service.add_condition(blend, key, presets);
            if let Some(old) = state.lighting.replace(handle) {
                service.remove_condition(blend, old, presets);
            }
            info!("scene: lighting {}: over {blend:.1} s", value_text(&value));
        }
        Loaded::PostFx { name, layer, state: s, cube: built } => {
            let Some(mut layers) = layers else {
                warn!("scene: post-FX {name}: the level has no post-FX layers");
                state.fields[field as usize] = Some(value);
                return;
            };
            let blend = value.blend();
            layers.scene.presets.insert(name.clone(), (Some(layer), *s));
            let fx = &mut ride.session.postfx;
            fx.add_preset(&name, layer);
            if fx.layer_of_preset(&name).is_none() {
                warn!("scene: post-FX {name}: its layer is not the level's");
                state.fields[field as usize] = Some(value);
                return;
            }
            if let (Some(cube), Some(built)) = (cube, built) {
                cube.add_runtime(*built);
            }
            if let Some(old) = state.postfx.replace(name.clone())
                && old != name
                && fx.layer_of_preset(&old) != fx.layer_of_preset(&name)
            {
                fx.start_requested(&old, blend);
            }
            fx.start(&name, blend, 1.0);
            info!("scene: post-FX {name}: started over {blend:.1} s");
        }
        Loaded::Sky { load, level } => {
            lighting.level = level;
            sky_in(*load, commands, value_text(&value));
        }
    }
    state.fields[field as usize] = Some(value);
}

fn sky_in(load: ssx_bevy_render::sky::SkyLoad, commands: &mut Commands, what: String) {
    commands.queue(move |world: &mut World| match ssx_bevy_render::sky::insert(world, load) {
        Ok(()) => info!("scene: sky {what} drawn"),
        Err(e) => warn!("scene: sky {what} is not drawn: {e:#}"),
    });
}

fn take_back(
    state: &mut SceneApplied,
    lighting: &mut GameLighting,
    ride: &mut Ride,
    field: SceneField,
    blend: f32,
    commands: &mut Commands,
) {
    match field {
        SceneField::Lighting => {
            if let Some(h) = state.lighting.take() {
                let GameLighting { service, presets, .. } = lighting;
                service.remove_condition(blend, h, presets);
            }
        }
        SceneField::PostFx => {
            if let Some(name) = state.postfx.take() {
                ride.session.postfx.start_requested(&name, blend);
            }
        }
        SceneField::Weather => weather(state, ride, None),
        SceneField::Sky => {
            if let Some(base) = state.sky_base.take() {
                lighting.level = base;
                match ssx_bevy_render::sky::load(lighting, ride.big_root()) {
                    Ok(load) => sky_in(load, commands, "of the level".into()),
                    Err(e) => warn!("scene: the level's own sky is not drawn again: {e:#}"),
                }
            }
        }
    }
    info!("scene: {} is the level's own again", field.name());
    state.fields[field as usize] = None;
}

fn weather(state: &mut SceneApplied, ride: &mut Ride, values: Option<WeatherValues>) {
    state.fields[SceneField::Weather as usize] = values.map(SceneValue::Weather);
    let Some(c) = ride.session.controllers.as_mut() else {
        return;
    };
    let channels = [Channel::Precipitation, Channel::Direction, Channel::Speed];
    for (entry, channel) in state.weather.iter_mut().zip(channels) {
        if let Some(id) = entry.take() {
            c.weather.pop(channel, id);
        }
    }
    let Some(w) = values else {
        info!("scene: weather taken back");
        return;
    };
    state.weather[0] = w.precipitation.map(|p| c.weather.push_precipitation(p));
    state.weather[1] = w.wind_direction.map(|d| c.weather.push_direction(Vec3::from_array(d)));
    state.weather[2] = w.wind_speed.map(|s| c.weather.push_speed(s));
    info!("scene: weather: {w:?}");
}
