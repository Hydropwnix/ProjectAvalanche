//! A lighting change over time (`Docs/research/keylight.md` §8.5, `lua.md` §7.3): the ride's scripts drive the
//! lighting service, the lighting manager cross-fades to the condition in force (`ssx_ui`'s `LightFade`: 0x82FE6338 /
//! 0x82FE5CE0) and [`GameLighting`] holds the frame's values; without a change nothing here writes.

use bevy::prelude::*;
use ssx_lua::game::controllers::Track;
use ssx_lua::game::objectives::Effect;
use ssx_physics::controllers::EntityController;

use ssx_bevy_render::lighting::GameLighting;
use ssx_bevy_render::lighting::fade::LightingFadeSet;
use ssx_bevy_world::ride::Ride;

/// The blend-out time and append mode of the entity's `GlobalLightingTrack` of a condition.
fn track_of(e: &EntityController, condition: u32) -> (f32, bool) {
    let found = e.controller.sets.kinds.iter().find_map(|t| match t {
        Track::GlobalLighting { condition: c, blend_out, append, .. } if c.hash == condition => {
            Some((blend_out.unwrap_or(0.0), *append))
        }
        _ => None,
    });
    found.unwrap_or((0.0, false))
}

/// A collection without a name in the vaults' dictionary takes the script's.
fn name(presets: &mut ssx_bevy_render::lighting::service::Presets, key: u32, text: &str) {
    if let Some(p) = presets.get_mut(&key).filter(|p| p.name.starts_with("0x")) {
        p.name = text.to_string();
    }
}

/// After every ride step: the step's lighting calls reach the service.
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
                // the node removes what it added (handle 0 is the drop's own entry)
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
        // the track's end (0x8293AF68), then another's begin (0x8293AEE0)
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

/// Every frame: a change of the condition starts a fade (0x82FBC5A0
/// → 0x82FD4C80), its clock runs (0x82FBC440 → 0x82FD4B50).
pub fn frame(ride: Option<Res<Ride>>, lighting: Option<ResMut<GameLighting>>) {
    let Some(mut lighting) = lighting else { return };
    let l = lighting.bypass_change_detection();
    let steps = ride.as_ref().map_or(l.driver.fade_step, |r| r.steps);
    // TODO(guess): the fade's clock is the ride's simulation clock (a pause holds it); settle: the caller of the render objects' slot +4 (vtable 0x8219DC18, 0x82FBC440).
    let dt = steps.saturating_sub(l.driver.fade_step) as f32 / ssx_physics::SIM_HZ;
    l.driver.fade_step = steps;
    let mut write = false;
    if l.service.serial != l.driver.serial {
        l.driver.serial = l.service.serial;
        if let Some(target) = l.service.collection(&l.presets) {
            let differ: Vec<&String> =
                target.textures.iter().filter(|(k, v)| l.preset.textures.get(*k) != Some(*v)).map(|(k, _)| k).collect();
            if !differ.is_empty() && !std::mem::replace(&mut l.driver.textures_noted, true) {
                // no blend of the disc changes one
                warn!(
                    "lighting: {} has other textures ({differ:?}): the game's texture entries take them at once \
                     (0x82FE63D4); the port keeps the level's",
                    target.name
                );
            }
            info!("lighting: {} over {} s at ride step {steps}", target.name, l.service.blend);
            l.fade.set(l.service.condition, &target, l.service.blend);
            l.fade.target = ssx_bevy_render::lighting::light_state(l.service.condition, &target);
            // TODO(guess): the frame of a change does not advance the new fade (0x82FD4C80 ends with a 0 s update); settle: the order of vtable 0x8219DC18's slots +4 and +0x38 in a frame.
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

/// Registers the fade's systems (`ssx_bevy_render::lighting::game::GameLightingPlugin` registered them in one crate):
/// the ride's lighting calls after every step, the fade's frame, then the constants (the lighting plugin's
/// `follow_lighting` runs after [`LightingFadeSet`]).
pub fn register(app: &mut App) {
    use ssx_bevy_core::ride_shared::RideStepSet;
    app.add_systems(FixedUpdate, read_ride.after(RideStepSet))
        .add_systems(Update, (read_ride, frame).chain().after(RideStepSet).in_set(LightingFadeSet));
}
