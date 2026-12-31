//! The level's particle world built: the rider's and the bots' sprays, the track's slots, the sun, the trails, the
//! textures; the rider's and the helicopter's effects once they exist.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use bevy::prelude::{UVec2, Vec4, info, warn};
use ssx_assets::particles::{self, BASE_SNOW_SPRAY, LOD_SNOW_SPRAY};

use super::{
    ParticleState, ParticleTexture, ParticleWorld, Scope, SlotEffect, Spray, StreamedSpray, SunSlot, TrailSlot, rider,
    tombstone,
};
use crate::particles::sim::{EffectInstance, Rng, SetArena};
use crate::particles::spray::SnowSprayDriver;
use crate::particles::track::{DefCache, TrackEffects};
use crate::particles::weather::WeatherManager;
use crate::ride::Ride;
use crate::rider::skin::RiderRig;

pub(super) fn build(
    root: &std::path::Path,
    ride: Option<&Ride>,
    lighting: Option<&ssx_bevy_render::lighting::GameLighting>,
    avalanche: Option<&crate::avalanche::AvalancheScene>,
    scope: Scope,
) -> ParticleState {
    let t0 = std::time::Instant::now();
    let all = scope == Scope::All;
    let mut world = ParticleState {
        spray: None,
        watched_spray: Default::default(),
        bot_sprays: Vec::new(),
        live_sprays: Default::default(),
        streamed_sprays: Vec::new(),
        sun: None,
        rider: None,
        // Particles off: neither the rider's nor the helicopter's own effects are loaded
        rider_tried: !all,
        heli: None,
        heli_tried: !all,
        defs: DefCache::default(),
        texture_names: Vec::new(),
        trails: Vec::new(),
        geotags: Default::default(),
        #[cfg(feature = "scripts")]
        scripted: Default::default(),
        tombstones: Default::default(),
        track: TrackEffects::default(),
        weather: WeatherManager::of_level(root, ride),
        arena: SetArena::default(),
        rng: Rng::default(),
        snapshots: Default::default(),
        clock: 0.0,
        last_render_time: 0.0,
        frame: 0,
        dt_smoothed: 1.0 / 60.0,
        last_step: 0,
        pending: 0.0,
        textures: Default::default(),
        registry: [Vec4::ZERO; crate::particles::sim::REGISTRY_NAMES.len()],
        unported: Default::default(),
        light: None,
        level: lighting.map(|l| l.level.clone()),
        switches: super::Switches::from_env(),
    };
    let (mut defs, mut names) = (DefCache::default(), Vec::new());
    // `SSX_SNOW_SPRAY=off` / `SSX_TRACK_FX=off` (debug switches)
    if !all {
        info!(
            "particles: Particles off: tombstones, geotag bursts, avalanche trails, course markers, death-pit clouds"
        );
    } else {
        match build_spray(root, &mut world.arena, &mut defs, &mut names, BASE_SNOW_SPRAY, false) {
            _ if ssx_bevy_render::post::env_is("SSX_SNOW_SPRAY", "off") => {
                info!("particles: no snow spray (SSX_SNOW_SPRAY=off)")
            }
            Ok(s) => world.spray = Some(s),
            Err(e) => warn!("particles: snow spray unavailable: {e:#}"),
        }
    }
    // every `BotSnowboarderRef` has a `lod_snowspray` component (`particles.md` §6.5); ghosts none — one per racer
    // request (`BotRace::requests`, as `ride::bots` draws them: the own ghost's request without its ghost too)
    let requests =
        ride.as_ref().and_then(|r| r.session.bots.as_ref()).filter(|_| all).map_or(0, |b| b.requests().len());
    for _ in 0..requests {
        match build_spray(root, &mut world.arena, &mut defs, &mut names, LOD_SNOW_SPRAY, true) {
            Ok(s) => world.bot_sprays.push(s),
            Err(e) => {
                warn!("particles: a bot's lod snow spray unavailable: {e:#}");
                break;
            }
        }
    }
    if !world.bot_sprays.is_empty() {
        let n = world.bot_sprays[0].effects.len();
        info!("particles: {} bots' lod_snowspray ({n} effects each)", world.bot_sprays.len());
    }
    // a Global Event ride's racers' pool: an entry's entity is a `BotSnowboarderRef` (its component the bots') or a
    // `GhostSnowboarderRef` (none) by its style (`Racers_SpawnEntities` 0x82503940); one spray per entry, which only an
    // entry with a bot's entity feeds
    let entries = ride
        .and_then(|r| r.session.bots.as_ref())
        .and_then(|b| b.spawner.as_ref())
        .filter(|_| all)
        .map_or(0, |sp| sp.entries.len());
    for _ in 0..entries {
        match build_spray(root, &mut world.arena, &mut defs, &mut names, LOD_SNOW_SPRAY, true) {
            Ok(spray) => world.streamed_sprays.push(StreamedSpray { entity: None, spray }),
            Err(e) => {
                warn!("particles: a racers' pool entity's lod snow spray unavailable: {e:#}");
                break;
            }
        }
    }
    if !world.streamed_sprays.is_empty() {
        info!("particles: the racers' pool's {} entities' lod_snowspray", world.streamed_sprays.len());
    }
    // a network session's live racers: the bots' lod spray, one built now (its textures load with the level's)
    // Docs/research/particles.md §6.5
    // PORT(choice): a live racer has the bots' `lod_snowspray` (every `BotSnowboarderRef`'s component) because it is
    // drawn as a bot (racer kind 1 or 2); a port feature: the original has no live racers.
    if all && ride.is_some_and(|r| r.live.is_some()) && !ssx_bevy_render::post::env_is("SSX_SNOW_SPRAY", "off") {
        let built = particles::load_snow_spray_files(root, LOD_SNOW_SPRAY).and_then(|loaded| {
            let spray = spray_of(&loaded.set, root, &mut world.arena, &mut defs, &mut names, true)?;
            Ok((loaded.set, spray))
        });
        match built {
            Ok((set, spray)) => {
                info!("particles: the live racers' lod_snowspray ({} effects each)", spray.effects.len());
                world.live_sprays.set = Some(set);
                world.live_sprays.add(spray);
            }
            Err(e) => warn!("particles: the live racers' lod snow spray unavailable: {e:#}"),
        }
    }
    if let Some(l) = &lighting {
        let drop = (l.drop_count > 0).then_some(l.drop_key);
        // maps (M8b): a map's new track has no track vault: none of the track's effects, tombstones or lights
        let track = l.disc_track();
        if track.is_none() {
            info!("particles: a map's new track: no track effects, tombstones or track lights");
        }
        match track.map(|t| TrackEffects::load(root, t, drop, scope, &mut world.arena, &mut defs, &mut names)) {
            None => {}
            Some(_) if ssx_bevy_render::post::env_is("SSX_TRACK_FX", "off") => {
                info!("particles: no track effects (SSX_TRACK_FX=off)")
            }
            Some(Ok(t)) => {
                let entities = t.offline.as_ref().map_or(0, |(c, _)| c.entities.len());
                let controlled = t.controlled();
                info!(
                    "particles: {} track effect slots ({controlled} on the {entities} entities' controllers)",
                    t.slots.len()
                );
                world.track = t;
            }
            Some(Err(e)) => warn!("particles: track effects unavailable: {e:#}"),
        }
        // entities (content16): a map's placed disc objects' particle nodes
        if let Some(m) = ride.and_then(|r| r.map.as_ref()).filter(|m| !m.placed.is_empty())
            && !ssx_bevy_render::post::env_is("SSX_TRACK_FX", "off")
        {
            match world.track.add_map(root, &m.placed, scope, &mut world.arena, &mut defs, &mut names) {
                Ok(n) => info!("particles: {n} effect slots of the map's {} placed disc objects", m.placed.len()),
                Err(e) => warn!("particles: the map's placed objects' effects unavailable: {e:#}"),
            }
        }
        // a survive event's tombstone entities (0x8244A9A0)
        let entities = ride.as_ref().and_then(|r| r.session.tombstones.as_ref()).map(|t| t.entities.len());
        if let (Some(track), Some(entities)) = (track, entities) {
            match tombstone::TombstoneSlots::load(root, track, entities, &mut defs, &mut names, &mut world.arena) {
                Ok((t, line)) => {
                    info!("particles: {line}");
                    world.tombstones = t;
                }
                Err(e) => warn!("particles: tombstones unavailable: {e:#}"),
            }
        }
        match track.map(|t| crate::particles::light::NearestLight::load(root, t)) {
            None => {}
            Some(Ok(light)) => world.light = Some(light),
            Some(Err(e)) => warn!("particles: track lights unavailable: {e:#}"),
        }
        // `SSX_SUN=off` (a debug switch)
        // the sun's glare is the game's sun: a package's sky may switch it off (`content.md` §15.1)
        let sun = all && l.sun_drawn() && !ssx_bevy_render::post::env_is("SSX_SUN", "off");
        if let Some(node) = l.preset.sun_node.as_ref().filter(|_| sun) {
            match defs.node(root, node) {
                Ok((def, _)) => {
                    crate::particles::track::textures_of(&def, &mut names);
                    info!("particles: the sun's glare {} ({})", def.name, l.preset.name);
                    world.sun = Some(SunSlot {
                        node: node.clone(),
                        instance: EffectInstance::new(def, &mut world.arena),
                        dir: l.sun,
                    });
                }
                Err(e) => warn!("particles: the sun's glare: {e:#}"),
            }
        }
    }
    // the avalanche entities' trails: one slot per entity and node of its model
    if let Some(scene) = &avalanche {
        for (s, set) in scene.sets.iter().enumerate() {
            for (k, c) in set.chunks.iter().enumerate() {
                for node in &scene.models[c.model].nodes {
                    match defs.node(root, node) {
                        Ok((def, _)) => {
                            crate::particles::track::textures_of(&def, &mut names);
                            world.trails.push(TrailSlot {
                                set: s,
                                chunk: k,
                                node: node.clone(),
                                instance: EffectInstance::new(def, &mut world.arena),
                                start: -1.0,
                                stop: -1.0,
                                blend: Vec::new(),
                            });
                        }
                        Err(e) => warn!("particles: avalanche trail: {e:#}"),
                    }
                }
            }
        }
        info!("particles: {} avalanche trail slots", world.trails.len());
    }
    let mut textures = Vec::new();
    for n in &names {
        match load_texture(root, n, world.level.as_deref()) {
            Ok(t) => textures.push(t),
            Err(e) => warn!("particles: texture {n}: {e:#}"),
        }
    }
    info!(
        "particles: {} particle sets, {} textures (loaded in {:.3} s)",
        world.arena.sets.len(),
        textures.len(),
        t0.elapsed().as_secs_f32()
    );
    world.textures = Arc::new(textures);
    (world.defs, world.texture_names) = (defs, names);
    world
}

fn build_spray(
    root: &std::path::Path,
    arena: &mut SetArena,
    defs: &mut DefCache,
    names: &mut Vec<String>,
    collection: u32,
    lod: bool,
) -> Result<Spray> {
    let loaded = particles::load_snow_spray_files(root, collection)?;
    spray_of(&loaded.set, root, arena, defs, names, lod)
}

/// A `ge_snowspray` set's component: an instance per distinct node of its table.
pub(super) fn spray_of(
    set: &particles::SnowSpraySet,
    root: &std::path::Path,
    arena: &mut SetArena,
    defs: &mut DefCache,
    names: &mut Vec<String>,
    lod: bool,
) -> Result<Spray> {
    let (mut effects, mut by_key, mut table) = (Vec::new(), HashMap::new(), [[None; 6]; 3]);
    for (s, row) in set.slots.iter().enumerate() {
        for (k, node) in row.iter().enumerate() {
            let Some(node) = node else { continue };
            let index = match by_key.get(&node.key) {
                Some(&i) => i,
                None => {
                    let (def, behaviour) = defs.node(root, node).context("spray node")?;
                    crate::particles::track::textures_of(&def, names);
                    effects.push(SlotEffect {
                        node: node.clone(),
                        instance: EffectInstance::new(def, arena),
                        behaviour,
                        start: -1.0,
                        stop: -1.0,
                        instant: false,
                    });
                    by_key.insert(node.key, effects.len() - 1);
                    effects.len() - 1
                }
            };
            table[s][k] = Some(index);
        }
    }
    Ok(Spray { effects, table, driver: SnowSprayDriver::new(lod), inputs: Default::default() })
}

/// A render action's `sTexture` (`fx_snowparticulate.dds` names the texture id `ssx:texture/fx/textures/
/// fx_snowparticulate`; a package's system names an id), every mip level, raw RGBA8; a package's texture as the level's
/// decision took it (`content.md` §15.5).
fn load_texture(
    root: &std::path::Path,
    name: &str,
    level: Option<&ssx_assets::content::level::LevelPackages>,
) -> Result<ParticleTexture> {
    let id = particles::texture_id(name).with_context(|| format!("{name:?}: not a texture id"))?;
    let content = ssx_assets::content::GameContent::of(root);
    let want = ssx_content::texture::Want::PLANE;
    let found = match level.filter(|l| l.textures.contains_key(&id)) {
        Some(l) => l.texture(&content, &id, &want)?,
        None => content.texture(&id, &want)?,
    };
    let levels = found.texture.levels;
    let first = levels.first().context("no levels")?;
    let (w, h) = (first.width, first.height);
    let chain = levels
        .into_iter()
        .enumerate()
        .take_while(|(i, l)| l.width == (w >> i).max(1) && l.height == (h >> i).max(1))
        .filter_map(|(_, l)| l.images.into_iter().next())
        .collect();
    Ok(ParticleTexture { name: name.to_owned(), size: UVec2::new(w, h), levels: chain })
}

/// The rider's other effects, loaded once the rig is posed: the boarder's nodes in the ride's loadout.
pub(super) fn load_rider_effects(
    w: &mut ParticleState,
    root: &std::path::Path,
    track: Option<&str>,
    rig: &RiderRig,
    ride: &Ride,
) {
    let (_, graph, _) = rig.anim.posed();
    load_rider_effects_of(w, root, track, &rig.summary, &ride.loadout, graph);
}

/// The rider's own effects from what they read: the character's summary (its first word is the character's name), the
/// ride's loadout and the rig's graph ([`load_rider_effects`] from the spawned rider, [`super::LoadedParticles`] from the
/// loaded one).
pub(super) fn load_rider_effects_of(
    w: &mut ParticleState,
    root: &std::path::Path,
    track: Option<&str>,
    summary: &str,
    loadout: &ssx_assets::character::Loadout,
    graph: &ssx_formats::crsf::SceneGraph,
) {
    w.rider_tried = true;
    // `SSX_RIDER_FX=off` (a debug switch)
    if ssx_bevy_render::post::env_is("SSX_RIDER_FX", "off") {
        return;
    }
    let name = summary.split_whitespace().next().unwrap_or(ssx_assets::character::DEFAULT_CHARACTER);
    let loadout = loadout.clone();
    let mut names = std::mem::take(&mut w.texture_names);
    let before = names.len();
    match rider::RiderEffects::load(root, track, name, &loadout, graph, &mut w.arena, &mut w.defs, &mut names) {
        Ok(r) => {
            let unbound: Vec<&str> =
                r.slots.iter().filter(|s| s.joint.is_none()).map(|s| s.node.joint_name.as_str()).collect();
            info!(
                "particles: {name}'s own effects with {:?} {:?}: {} slots ({})",
                loadout.items,
                loadout.descriptions,
                r.slots.len(),
                if unbound.is_empty() { "all on rig joints".to_owned() } else { format!("no joint: {unbound:?}") }
            );
            w.rider = Some(r);
        }
        Err(e) => warn!("particles: the rider's effects unavailable: {e:#}"),
    }
    w.texture_names = names;
    load_new_textures(w, root, before);
}

/// The drop helicopter's effects, loaded once it is spawned: its particle nodes (LOD 0) on its rig's joints.
pub(super) fn load_heli_effects(
    w: &mut ParticleState,
    root: &std::path::Path,
    heli: &crate::ride::helicopter::HeliVisual,
) {
    load_heli_effects_of(w, root, &heli.particle_nodes, heli.rig());
}

/// The helicopter's effects from its particle nodes and its rig's graph ([`load_heli_effects`] from the spawned
/// helicopter, [`super::LoadedParticles`] from the loaded one).
pub(super) fn load_heli_effects_of(
    w: &mut ParticleState,
    root: &std::path::Path,
    particle_nodes: &[ssx_assets::particles::ParticleNode],
    rig: &ssx_formats::crsf::SceneGraph,
) {
    w.heli_tried = true;
    let mut names = std::mem::take(&mut w.texture_names);
    let before = names.len();
    let nodes = particle_nodes.iter().map(|n| ("heli".to_owned(), n.clone()));
    match rider::RiderEffects::from_nodes(root, nodes, rig, &mut w.arena, &mut w.defs, &mut names) {
        Ok(r) => {
            let unbound: Vec<&str> =
                r.slots.iter().filter(|s| s.joint.is_none()).map(|s| s.node.joint_name.as_str()).collect();
            info!(
                "particles: the helicopter's effects: {} slots ({})",
                r.slots.len(),
                if unbound.is_empty() { "all on rig joints".to_owned() } else { format!("no joint: {unbound:?}") }
            );
            w.heli = Some(r);
        }
        Err(e) => warn!("particles: the helicopter's effects unavailable: {e:#}"),
    }
    w.texture_names = names;
    load_new_textures(w, root, before);
}

/// The hot reload (`render::reload`): the textures whose ids `touched` names, loaded again; the others kept (a new
/// texture list, so the render world uploads it again). Returns how many were reloaded.
pub fn reload_textures(
    world: &mut ParticleWorld,
    root: &std::path::Path,
    touched: impl Fn(&ssx_content::ContentId) -> bool,
) -> usize {
    let Some(w) = world.0.settle() else { return 0 };
    let mut n = 0;
    let all: Vec<ParticleTexture> = w
        .textures
        .iter()
        .map(|t| {
            let changed = particles::texture_id(&t.name).is_some_and(|id| touched(&id));
            match changed.then(|| load_texture(root, &t.name, w.level.as_deref())) {
                Some(Ok(new)) => {
                    n += 1;
                    new
                }
                Some(Err(e)) => {
                    warn!("particles: texture {} not reloaded: {e:#}", t.name);
                    ParticleTexture { name: t.name.clone(), size: t.size, levels: t.levels.clone() }
                }
                None => ParticleTexture { name: t.name.clone(), size: t.size, levels: t.levels.clone() },
            }
        })
        .collect();
    if n > 0 {
        w.textures = Arc::new(all);
    }
    n
}

/// Loads the texture names added since `before` into the frame's textures.
pub(super) fn load_new_textures(w: &mut ParticleState, root: &std::path::Path, before: usize) {
    if w.texture_names.len() <= before {
        return;
    }
    let mut textures: Vec<ParticleTexture> = Vec::new();
    for n in &w.texture_names[before..] {
        match load_texture(root, n, w.level.as_deref()) {
            Ok(t) => textures.push(t),
            Err(e) => warn!("particles: texture {n}: {e:#}"),
        }
    }
    let mut all: Vec<ParticleTexture> = w
        .textures
        .iter()
        .map(|t| ParticleTexture { name: t.name.clone(), size: t.size, levels: t.levels.clone() })
        .collect();
    all.extend(textures);
    w.textures = Arc::new(all);
}
