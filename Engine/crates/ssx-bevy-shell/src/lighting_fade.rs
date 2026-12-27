use bevy::prelude::*;
use ssx_lua::game::controllers::Track;
use ssx_lua::game::objectives::Effect;
use ssx_physics::controllers::EntityController;

use crate::render::lighting::GameLighting;
use crate::render::lighting::fade::LightingFadeSet;
use crate::ride::Ride;

fn track_of(e: &EntityController, condition: u32) -> (f32, bool) {
    let found = e.controller.sets.kinds.iter().find_map(|t| match t {
        Track::GlobalLighting { condition: c, blend_out, append, .. } if c.hash == condition => {
            Some((blend_out.unwrap_or(0.0), *append))
        }
        _ => None,
    });
    found.unwrap_or((0.0, false))
}

fn name(presets: &mut crate::render::lighting::service::Presets, key: u32, text: &str) {
    if let Some(p) = presets.get_mut(&key).filter(|p| p.name.starts_with("0x")) {
        p.name = text.to_string();
    }
}

pub fn read_ride(ride: Option<Res<Ride>>, lighting: Option<ResMut<GameLighting>>) {
    let (Some(ride), Some(mut lighting)) = (ride, lighting) else { return };
    let GameLighting { service, presets, driver: d, .. } = lighting.bypass_change_detection();
    if d.off || d.read_step == Some(ride.steps) {
        return;
    }
    d.read_step = Some(ride.steps);
    if let Some(o) = ride.session.objectives.as_ref() {
        let start = if d.read_time > 0.0 { 0 } else { d.read_effects.min(o.effects.len()) };
        for (_, effect) in &o.effects[start..] {
            match effect {
                Effect::LightingOverrideFromParam { target, source } => {
                    service.override_from_param(&target.text, &source.text, presets);
                }
                Effect::LightingOverrideRemove(target) => service.remove_override(&target.text),
                Effect::LightingFlush(blend) => service.flush(*blend, presets),
                Effect::SurviveFogBegin { source } => {
                    name(presets, source.hash, &source.text);
                    d.fog.0 = service.add_condition(0.0, source.hash, presets);
                }
                Effect::SurviveFogTarget { target, on: true, blend } => {
                    name(presets, target.hash, &target.text);
                    d.fog.1 = service.add_condition(*blend, target.hash, presets);
                }
                Effect::SurviveFogTarget { on: false, blend, .. } if d.fog.1 != 0 => {
                    service.remove_condition(*blend, std::mem::take(&mut d.fog.1), presets);
                }
                Effect::SurviveFogEnd => {
                    for handle in [std::mem::take(&mut d.fog.0), std::mem::take(&mut d.fog.1)] {
                        if handle != 0 {
                            service.remove_condition(0.0, handle, presets);
                        }
                    }
                }
                _ => {}
            }
        }
        d.read_effects = o.effects.len();
        d.read_time = o.runner.time;
    }
    let Some(controllers) = ride.session.controllers.as_ref() else { return };
    for e in &controllers.entities {
        let id = (e.instance, e.placement);
        let now = e.fx.lighting.as_ref().map(|(condition, blend_in)| (condition.hash, *blend_in));
        if let Some((condition, _)) = &e.fx.lighting {
            name(presets, condition.hash, &condition.text);
        }
        let before = d.tracks.get(&id).copied();
        if before.map(|b| b.0) == now.map(|n| n.0) {
            continue;
        }
        if let Some((condition, handle, append)) = before {
            let (blend_out, _) = track_of(e, condition);
            match append {
                true => service.remove_appended(blend_out, handle, presets),
                false => service.remove_condition(blend_out, handle, presets),
            }
            d.tracks.remove(&id);
        }
        if let Some((condition, blend_in)) = now {
            let (_, append) = track_of(e, condition);
            let handle = match append {
                true => service.add_appended(blend_in, condition, presets),
                false => service.add_condition(blend_in, condition, presets),
            };
            d.tracks.insert(id, (condition, handle, append));
        }
    }
}

pub fn frame(ride: Option<Res<Ride>>, lighting: Option<ResMut<GameLighting>>) {
    let Some(mut lighting) = lighting else { return };
    let l = lighting.bypass_change_detection();
    let steps = ride.as_ref().map_or(l.driver.fade_step, |r| r.steps);
    let dt = steps.saturating_sub(l.driver.fade_step) as f32 / ssx_physics::SIM_HZ;
    l.driver.fade_step = steps;
    let mut write = false;
    if l.service.serial != l.driver.serial {
        l.driver.serial = l.service.serial;
        if let Some(target) = l.service.collection(&l.presets) {
            let differ: Vec<&String> =
                target.textures.iter().filter(|(k, v)| l.preset.textures.get(*k) != Some(*v)).map(|(k, _)| k).collect();
            if !differ.is_empty() && !std::mem::replace(&mut l.driver.textures_noted, true) {
                warn!(
                    "lighting: {} has other textures ({differ:?}): the game's texture entries take them at once \
                     (0x82FE63D4); the port keeps the level's",
                    target.name
                );
            }
            info!("lighting: {} over {} s at ride step {steps}", target.name, l.service.blend);
            l.fade.set(l.service.condition, &target, l.service.blend);
            l.fade.target = crate::render::lighting::light_state(l.service.condition, &target);
            l.driver.fading = true;
            write = true;
        }
    } else if l.driver.fading && dt > 0.0 {
        l.fade.step(dt);
        write = true;
    }
    if write {
        let now = l.fade.current();
        l.driver.fading = l.fade.alpha() < 1.0;
        let fading = l.driver.fading;
        l.take(&now, fading);
        lighting.set_changed();
    }
}

pub fn register(app: &mut App) {
    app.add_systems(FixedUpdate, read_ride.after(ssx_bevy_core::RideStepSet))
        .add_systems(Update, (read_ride, frame).chain().after(ssx_bevy_core::RideStepSet).in_set(LightingFadeSet));
}
