//! The particle manager's update (once per game update, 30 Hz: the records of every slot) and the render object's step
//! every drawn frame on the last two updates' records interpolated at the render clock ([`super::snapshot`]): the Lynx
//! update, the depth sort, the draws (`Docs/research/particles.md` §2, §3.1, §4).

use std::sync::Arc;

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use ssx_assets::particles::ParticleNode;

use super::load::{load_heli_effects, load_new_textures, load_rider_effects};
use super::snapshot::Records;
use super::watched_spray::{Rider, choose};
use super::{ParticleFrame, ParticleLight, ParticleState, ParticleWorld, SUN_DISTANCE, Spray, rider, shadow_query};
use crate::particles::render::FrameDraws;
use crate::particles::sim::{Context, Draw, DrawBuffers, EffectInstance, RecordView, Visibility};
use crate::particles::spray::{EffectRecord, SprayInputs};
use crate::ride::Ride;
use crate::rider::anim::JointRecord;
use crate::rider::skin::RiderRig;
use ssx_bevy_render::lighting::game::GameLightUniform;
use ssx_bevy_render::post::GamePostCamera;

/// The newest step's world joint records of the rider: `ParticleManager_Update` 0x8295B8E0 runs once per simulation
/// step after the world update (`RenderObjStateMgr_UpdateAllSlot14` 0x829E68E0 in 0x823D18B8, before
/// `FSGameSimulation_WriteViewState`), and a joint locator (`EntityPoseLocation` 0x82995FA0; init 0x829968B8: +0x14 =
/// the entity's pose interface 0x65560828) reads the animation object's world pose of that step (slot +0x18,
/// forwarded at 0x82940FD0) — not the render frame's interpolation of the last two steps; the drawn frames interpolate
/// the records of the last two updates instead ([`super::snapshot`]).
fn newest_joints(rig: &RiderRig, ride: &Ride) -> Vec<JointRecord> {
    let (pose, graph, _) = rig.anim.posed();
    crate::rider::anim::world_records(graph, &pose.nodes, ride.step().0.traj)
}

/// The locator transform (0x82995FA0 → 0x824F15B0): the joint's world record ∘ the node's.
fn compose(joint: &GlobalTransform, node: &ParticleNode) -> (Vec3, Quat, Vec3) {
    let (js, jq, jp) = joint.to_scale_rotation_translation();
    rider::compose(&JointRecord { s: js, q: jq, p: jp }, node)
}

/// The spray's records for this update: the switches, the `Board` locators, the driver's apply.
fn spray_records(
    spray: &mut Spray,
    ride: &Ride,
    clock: f32,
    board: &JointRecord,
    precipitation: f32,
) -> (Vec<EffectRecord>, SprayInputs) {
    spray.inputs.step(ride);
    let inputs = spray.inputs.inputs(ride);
    let records = driver_records(spray, &inputs, clock, board, precipitation);
    (records, inputs)
}

fn driver_records(
    spray: &mut Spray,
    inputs: &SprayInputs,
    clock: f32,
    board: &JointRecord,
    precipitation: f32,
) -> Vec<EffectRecord> {
    let inputs = *inputs;
    // SnowSpray update (slot 1): switches → the component's on / off (0x8295B5F8 / 0x8295B658)
    let present = spray.table.map(|row| row.map(|e| e.is_some()));
    for (s, k, on) in spray.driver.update(&inputs, &present) {
        let Some(e) = spray.table[s][k] else { continue };
        let slot = &mut spray.effects[e];
        (slot.start, slot.stop, slot.instant) = if on { (clock, -1.0, false) } else { (-1.0, clock, false) };
    }
    // records (0x8295BA04 loop), then the driver's apply (slot 2) on the effects that are on
    let mut records: Vec<EffectRecord> = spray
        .effects
        .iter()
        .map(|e| {
            let (scale, rotation, position) = rider::compose(board, &e.node);
            let blend = crate::particles::inputs::default_blend(e.behaviour.as_deref(), &inputs, precipitation);
            EffectRecord { scale, rotation, position, ao: inputs.ao, blend }
        })
        .collect();
    for (s, row) in spray.table.iter().enumerate() {
        for (k, e) in row.iter().enumerate() {
            if let Some(e) = e
                && spray.driver.is_on(s, k)
            {
                spray.driver.apply(k, &mut records[*e]);
            }
        }
    }
    records
}

/// A bot's snow-spray inputs: its replayed pose block's game state at the replay clock (`ghost.md` §3).
pub(super) fn bot_spray_inputs(pose: &ssx_assets::ghosts::GhostPose) -> SprayInputs {
    use ssx_formats::ghost::{FLAG_GROUND_RAY, FLAG_IN_AIR, FLAG_IS_AWESOME};
    SprayInputs {
        is_awesome: pose.flags & FLAG_IS_AWESOME != 0,
        velocity: Vec3::from_array(pose.velocity),
        spray_velocity: Vec3::X * pose.snow_spray_speed,
        snow_spray: Vec3::from_array(pose.snow_spray_carving),
        landing_impact: pose.landing_impact,
        ground_contact: pose.flags & FLAG_GROUND_RAY != 0,
        in_air: pose.flags & FLAG_IN_AIR != 0,
        snow_coverage: pose.snow_coverage,
        // Docs/research/bots.md §10
        // TODO(guess): the bot's AO component holds 1.0, its constructor's value (0x8294FD68): its `AoGroundContactTrack` needs interface 0x57EF8508 (and `WorldAo` 0xC5AB0A1E), creator 0x82928AB0, and two component classes answer 0x57EF8508 (QueryInterface 0x82AC0440, 0x82ACA240); settle: that interface's owner for a `ghost_<character>` animatable.
        ao: 1.0,
        ..SprayInputs::default()
    }
}

/// The records of a spray's effects for this update.
fn spray_views(spray: &Spray, records: Vec<EffectRecord>) -> Vec<RecordView> {
    spray
        .effects
        .iter()
        .zip(records)
        .map(|(e, r)| RecordView {
            scale: r.scale,
            rotation: r.rotation,
            position: r.position,
            start: e.start,
            stop: e.stop,
            instant_off: e.instant,
            ao: r.ao,
            blend: r.blend,
        })
        .collect()
}

/// A network session's live racers' lod sprays (`super::live_spray`): each drawn racer's spray on its `Board` record,
/// driven by its view's block; a freed spray driven off on its last record (its particles die out). Nothing without
/// the session's pool.
fn live_spray_records(
    w: &mut ParticleState,
    bots: Option<&crate::ride::bots::Bots>,
    root: Option<&ssx_bevy_render::lighting::BigRoot>,
    clock: f32,
    precipitation: f32,
) -> Vec<Vec<RecordView>> {
    let (Some(bots), Some(root)) = (bots, root) else { return Vec::new() };
    if w.live_sprays.pool.is_empty() {
        return Vec::new();
    }
    let before = w.texture_names.len();
    let ParticleState { live_sprays, arena, defs, texture_names, .. } = w;
    let build = |set: &ssx_assets::particles::SnowSpraySet, arena: &mut crate::particles::sim::SetArena| {
        super::load::spray_of(set, &root.0, arena, defs, texture_names, true)
    };
    match live_sprays.assign(bots.live.sprays(), arena, build, bot_spray_inputs) {
        Ok(true) => load_new_textures(w, &root.0, before),
        Ok(false) => {}
        Err(e) => {
            // no further sprays built (the racers beyond the pool go without)
            warn!("particles: a live racer's lod snow spray unavailable: {e:#}");
            w.live_sprays.set = None;
        }
    }
    let mut out = Vec::with_capacity(w.live_sprays.pool.len());
    for s in &mut w.live_sprays.pool {
        let Some(board) = s.board else {
            out.push(Vec::new());
            continue;
        };
        if s.rider.is_some() && s.rider.map(Rider::Live) == w.watched_spray.rider {
            s.inputs = super::live_spray::off();
        }
        let records = driver_records(&mut s.spray, &s.inputs, clock, &board, precipitation);
        out.push(spray_views(&s.spray, records));
    }
    out
}

/// A Global Event ride's racers' pool's sprays (`ParticleState::streamed_sprays`): each entry's from
/// [`entry_spray_source`], driven by the game state of the pose block (the rewind playback's, as a bot's by its replay's,
/// `ghost.md` §7.3). An entry without one writes none, so its effects keep their last records: a released entity stays
/// in the world with its spray in the manager's update list (`Racers_Deactivate` 0x82501990 takes it out of the group
/// "ghost" only), and its ring, neither cleared (vt+0x14 0x82ABCCD0 sets `BLN_RewindActive` alone) nor read at a new time
/// (0x824FDBE0 sets record-held entries' only), gives it the pose and state of its last read. A destroyed entity's
/// spray ([`spray_entity`] no longer its own) is reset first: its particles gone at once, its next entity's spray as new.
fn streamed_spray_records(
    w: &mut ParticleState,
    race: Option<&ssx_physics::session::bots::BotRace>,
    bots: Option<&crate::ride::bots::Bots>,
    clock: f32,
    precipitation: f32,
) -> Vec<Vec<RecordView>> {
    let sp = race.and_then(|r| r.spawner.as_ref());
    let ParticleState { streamed_sprays, arena, watched_spray, .. } = w;
    let mut out = Vec::with_capacity(streamed_sprays.len());
    for (k, s) in streamed_sprays.iter_mut().enumerate() {
        let entity = spray_entity(sp, k);
        if s.entity.is_some() && s.entity != entity {
            super::live_spray::reset(&mut s.spray, arena);
        }
        s.entity = entity;
        let Some((board, pose)) = bots.and_then(|b| entry_spray_source(sp, k, b.streamed.sprays())) else {
            out.push(Vec::new());
            continue;
        };
        let full = watched_spray.rider == Some(Rider::Streamed(k));
        let inputs = if full { super::live_spray::off() } else { bot_spray_inputs(pose) };
        let records = driver_records(&mut s.spray, &inputs, clock, &board, precipitation);
        out.push(spray_views(&s.spray, records));
    }
    out
}

/// Every drawn rider with a spray, its board and its pose.
fn sprayed<'a>(
    ride: &'a Ride,
    bots: &'a crate::ride::bots::Bots,
) -> impl Iterator<Item = (Rider, JointRecord, &'a ssx_assets::ghosts::GhostPose)> {
    let race = ride.session.bots.as_ref();
    let sp = race.and_then(|r| r.spawner.as_ref());
    let recorded = race.filter(|r| r.running).into_iter().flat_map(|race| {
        bots.boards
            .iter()
            .enumerate()
            .filter_map(|(k, board)| Some((Rider::Bot(k), (*board)?, race.request_racer(k)?.1.pose.as_ref()?)))
    });
    let live = bots.live.sprays().map(|(id, board, pose)| (Rider::Live(id), board, pose));
    let streamed = bots.streamed.sprays().filter_map(move |(id, board, pose)| {
        spray_entity(sp, usize::from(id)).map(|_| (Rider::Streamed(usize::from(id)), board, pose))
    });
    recorded.chain(live).chain(streamed)
}

/// A drawn rider's block with its own velocity word: a live racer's is its samples' own (`pose`), a replayed or streamed
/// one's is not the ring's pose it is drawn in (`ssx_assets::ghosts::GhostPlayback::recorded_pose`).
fn recorded(ride: &Ride, rider: Rider, pose: &ssx_assets::ghosts::GhostPose) -> Option<ssx_assets::ghosts::GhostPose> {
    let race = ride.session.bots.as_ref()?;
    match rider {
        Rider::Live(_) => Some(*pose),
        Rider::Bot(k) => race.request_racer(k)?.1.recorded_pose(),
        Rider::Streamed(k) => race.spawner.as_ref()?.entries.get(k)?.recorded_pose(),
    }
}

/// The watched rider's full spray, in place of the player's, who waits: its records and its board's place.
fn watched_records(
    w: &mut ParticleState,
    ride: &Ride,
    src: Sources,
    clock: f32,
    precipitation: f32,
) -> Option<(Vec<RecordView>, Vec3)> {
    let ParticleState { spray, watched_spray: watched, arena, .. } = w;
    let spray = spray.as_mut()?;
    let riders = || src.bots.into_iter().flat_map(|b| sprayed(ride, b));
    let chosen =
        src.spectator.and_then(|s| choose(watched.rider, s, src.camera, riders().map(|(id, board, _)| (id, board.p))));
    if watched.rider != chosen {
        super::live_spray::reset(spray, arena);
        spray.driver.lod = false;
        watched.take(chosen);
    }
    let (_, board, pose) = riders().find(|r| Some(r.0) == chosen)?;
    let inputs = watched.inputs(&recorded(ride, chosen?, pose)?, board.p, ride.world());
    let records = driver_records(spray, &inputs, clock, &board, precipitation);
    Some((spray_views(spray, records), board.p))
}

/// The entity whose snow-spray component the racers' pool's entry `k` has: its [`Entry::entity_serial`] while its entity
/// is a `BotSnowboarderRef` (a `GhostSnowboarderRef` has none, `particles.md` §6.5).
///
/// The spawner's teardown destroys the entity (0x825029E8 → 0x82D3D9F8), and its components with it
/// (0x82D44668): the spray component's detach (vt+0x1C 0x8295A0A0 → 0x8295B108) takes its emitter object off the
/// particle manager's update list +0x3684, its vt+0x2C (0x82958250) deletes that object, the particle component's
/// detach (0x82951B08 → 0x8295B080) destroys each effect's active info (0x8295AFF8) and its destructor (0x82951E28)
/// releases each effect's slot (0x8295B518), freeing the instance with its emitters and live particles (0x829AE818,
/// 0x829B1650). So nothing of the old spray goes on, its particles do not die out; a new entity's spray starts as new
/// (its emitter object's constructor 0x829AF2A0: every effect off, +0x2C + 2i clear).
///
/// [`Entry::entity_serial`]: ssx_physics::session::bots::spawner::Entry::entity_serial
fn spray_entity(sp: Option<&ssx_physics::session::bots::spawner::Spawner>, k: usize) -> Option<u32> {
    use ssx_physics::session::bots::spawner::Template;
    let e = sp?.entries.get(k)?;
    matches!(e.entity, Some(Template::Bot { .. })).then_some(e.entity_serial)
}

/// What the racers' pool's entry `k` sprays on: its streamed player's drawn `Board` record and the pose block its ring
/// blends at the session's clock (`EntityPoseLocation` 0x82995FA0 reads the entity's pose, which `ride/bots/live.rs`
/// takes from the entry's ring), when the entry's entity is a `BotSnowboarderRef` (`Racers_SpawnEntities` 0x82503940 by
/// the entry's style; a `GhostSnowboarderRef` has no snow-spray component, `particles.md` §6.5) and `drawn` (the
/// streamed players drawn, by entry) has its player.
fn entry_spray_source<'a>(
    sp: Option<&ssx_physics::session::bots::spawner::Spawner>,
    k: usize,
    mut drawn: impl Iterator<Item = (u16, JointRecord, &'a ssx_assets::ghosts::GhostPose)>,
) -> Option<(JointRecord, &'a ssx_assets::ghosts::GhostPose)> {
    use ssx_physics::session::bots::spawner::Template;
    let entity = sp.and_then(|sp| sp.entries.get(k)).and_then(|e| e.entity);
    if !matches!(entity, Some(Template::Bot { .. })) {
        return None;
    }
    drawn.find(|r| usize::from(r.0) == k).map(|(_, board, pose)| (board, pose))
}

/// The manager's dt for this frame: the new steps' length, or the elapsed whole 1/30 s updates; `None`: no update due.
// PORT(choice): with a ride the manager update runs once per frame after the frame's steps, over their summed length,
// and its snapshot is stamped with the newest step; the console runs it after every step (0x823D18B8), a snapshot each.
// The records read what the port steps and draws in the frame (the avalanche's chunks, the racers, the helicopter), so
// a frame of two or more steps (below 30 fps, or after a stall) draws between the update before them and its own.
fn manager_dt(w: &mut ParticleState, ride: Option<&Ride>, real_dt: f32) -> Option<f32> {
    match ride {
        Some(ride) => {
            if ride.steps == w.last_step {
                return None;
            }
            if ride.steps < w.last_step {
                w.last_step = 0; // respawn: the ride restarted its step count
            }
            let dt = (ride.steps - w.last_step) as f32 * ride.step().1 / 60.0;
            w.last_step = ride.steps;
            Some(dt)
        }
        None => {
            w.pending += real_dt;
            let n = (w.pending * 30.0).floor();
            if n < 1.0 {
                return None;
            }
            w.pending -= n / 30.0;
            // several elapsed updates run as one: Lynx clamps its dt to 0.1 s anyway
            Some(n.min(3.0) / 30.0)
        }
    }
}

/// A frame's step: its draws as the render world uploads them and the lighting preset's constants.
pub(super) struct Done {
    draws: FrameDraws,
    light: GameLightUniform,
}

/// The game camera of the frame: the culling's planes, the sort's view, the draws' axis.
#[derive(Clone, Copy)]
struct View {
    clip_from_world: Mat4,
    view_from_world: Mat4,
    position: Vec3,
    forward: Vec3,
    tan_half_fov: f32,
}

impl View {
    fn visibility(&self, rec: &RecordView, inst: &EffectInstance) -> Visibility {
        let (radius, _) = inst.cull_params();
        crate::particles::track::visibility(
            rec.position,
            rec.scale,
            radius,
            &self.clip_from_world,
            self.position,
            self.tan_half_fov,
        )
    }
}

/// What the manager update reads besides the particle state: the ride, the rider's rig, the racers, the helicopter,
/// the avalanche, the data root and the camera's position.
#[derive(Clone, Copy)]
struct Sources<'a> {
    ride: Option<&'a Ride>,
    rig: Option<&'a RiderRig>,
    bots: Option<&'a crate::ride::bots::Bots>,
    heli: Option<&'a crate::ride::helicopter::HeliVisual>,
    avalanche: Option<&'a crate::avalanche::AvalancheScene>,
    big_root: Option<&'a ssx_bevy_render::lighting::BigRoot>,
    camera: Vec3,
    spectator: Option<&'a crate::camera::spectator::Spectator>,
}

/// The effect records the level's own slots bind (every instance but the scripts'): the manager's 0x180 are shared
/// by everything a level plays (0x8295B1E4–0x8295B31C).
#[cfg(feature = "scripts")]
fn bound_records(w: &ParticleState) -> usize {
    w.spray.as_ref().map_or(0, |s| s.effects.len())
        + w.bot_sprays.iter().map(|s| s.effects.len()).sum::<usize>()
        + w.live_sprays.pool.iter().map(|s| s.spray.effects.len()).sum::<usize>()
        + w.streamed_sprays.iter().filter(|s| s.entity.is_some()).map(|s| s.spray.effects.len()).sum::<usize>()
        + w.rider.as_ref().map_or(0, |r| r.slots.len())
        + w.heli.as_ref().map_or(0, |r| r.slots.len())
        + w.track.slots.len()
        + w.trails.len()
        + usize::from(w.sun.is_some())
        + w.geotags.slots.len()
        + w.tombstones.slots.len()
}

/// `ParticleManager_Update` 0x8295B8E0, once per game update ([`manager_dt`]): the clock advanced, the slots switched
/// and every slot's record written, then the records into the render state's snapshots with the clock, the query
/// point and the weather ([`super::snapshot`]); the drawn frames step the effects on them.
fn manager_update(
    w: &mut ParticleState,
    src: Sources,
    geotag_bursts: Option<ResMut<ssx_bevy_render::geotags::GeotagBursts>>,
    #[cfg(feature = "scripts")] scripts: Option<&mut super::scripted::ScriptEffects>,
    dt: f32,
) {
    let Sources { ride, rig, bots: bot_boards, heli, avalanche, big_root, camera: cam_pos, .. } = src;
    w.clock += dt; // +0x367C (0x8295B8E0)
    let clock = w.clock;
    // the geotags' pickups since the last update, at this update's clock
    if let (Some(mut queued), Some(root)) = (geotag_bursts, big_root) {
        let pending = std::mem::take(&mut queued.pending);
        if !pending.is_empty() {
            let before = w.texture_names.len();
            for line in w.geotags.start(pending, &root.0, &mut w.defs, &mut w.texture_names, &mut w.arena, clock) {
                info!("particles: {line}");
            }
            load_new_textures(w, &root.0, before);
        }
    }
    // the trigger entities' weather tracks, then the WeatherManager's update
    if let Some(c) = ride.and_then(|r| r.session.controllers.as_ref()) {
        w.weather.follow(&c.weather);
    }
    w.weather.update(dt);
    let mut weather = w.weather.weather();
    if let Some(p) = w.switches.precipitation {
        weather.precipitation = p;
    }
    // the rider's joints of the newest step
    let rider_rig = ride.zip(rig);
    let joints = rider_rig.map(|(ride, rig)| newest_joints(rig, ride));
    let board = rig.and_then(|r| r.anim.posed().1.find("Board"));
    let mut spray_inputs = None;
    let mut spray_recs: Vec<RecordView> = Vec::new();
    let watched = ride.and_then(|r| watched_records(w, r, src, clock, weather.precipitation));
    let watched_at = watched.as_ref().map(|w| w.1);
    if let (Some(ride), Some(spray), Some((records, _))) = (ride, w.spray.as_mut(), watched) {
        spray.inputs.step(ride);
        spray_inputs = Some(spray.inputs.inputs(ride));
        spray_recs = records;
    } else if let (Some(ride), Some(spray), Some(board)) =
        (ride, w.spray.as_mut(), joints.as_ref().zip(board).and_then(|(j, b)| j.get(b)))
    {
        let (records, inputs) = spray_records(spray, ride, clock, board, weather.precipitation);
        spray_recs = spray
            .effects
            .iter()
            .zip(records)
            .map(|(e, r)| RecordView {
                scale: r.scale,
                rotation: r.rotation,
                position: r.position,
                start: e.start,
                stop: e.stop,
                instant_off: e.instant,
                ao: r.ao,
                blend: r.blend,
            })
            .collect();
        spray_inputs = Some(inputs);
    }
    // the bots' lod sprays on their `Board` records of the newest update (`EntityPoseLocation` 0x82995FA0 reads the
    // animation's pose), driven by their replayed game state
    let mut bot_recs: Vec<Vec<RecordView>> = Vec::new();
    if let (Some(race), Some(drawn)) = (ride.and_then(|r| r.session.bots.as_ref()), bot_boards) {
        for (k, spray) in w.bot_sprays.iter_mut().enumerate() {
            let (Some((_, b)), Some(Some(board))) = (race.request_racer(k), drawn.boards.get(k)) else {
                bot_recs.push(Vec::new());
                continue;
            };
            // the game state of the block the rewind playback last wrote the element (`Bot::pose`; it keeps it once the
            // playback ended)
            let lod = w.watched_spray.rider != Some(Rider::Bot(k));
            let inputs = match b.pose.as_ref().filter(|_| race.running && lod) {
                Some(pose) => bot_spray_inputs(pose),
                None => SprayInputs { ao: 1.0, ..SprayInputs::default() },
            };
            let records = driver_records(spray, &inputs, clock, board, weather.precipitation);
            bot_recs.push(
                spray
                    .effects
                    .iter()
                    .zip(records)
                    .map(|(e, r)| RecordView {
                        scale: r.scale,
                        rotation: r.rotation,
                        position: r.position,
                        start: e.start,
                        stop: e.stop,
                        instant_off: e.instant,
                        ao: r.ao,
                        blend: r.blend,
                    })
                    .collect(),
            );
        }
    }
    let live_recs = live_spray_records(w, bot_boards, big_root, clock, weather.precipitation);
    let race = ride.and_then(|r| r.session.bots.as_ref());
    let streamed_recs = streamed_spray_records(w, race, bot_boards, clock, weather.precipitation);
    // the rider's other effects: the controller's tracks and the `.pbs` triggers, then the records
    let mut rider_recs: Vec<Option<RecordView>> = Vec::new();
    if let (Some(ride), Some(rider), Some(inputs), Some(joints)) =
        (ride, w.rider.as_mut(), spray_inputs.as_ref(), joints.as_ref())
    {
        // `SSX_RIDER_TRICKY=awesome|super` (a debug switch): the Tricky state for the `.pbs` inputs
        let mut fx_inputs = *inputs;
        if let Some(sup) = w.switches.tricky {
            (fx_inputs.is_awesome, fx_inputs.is_super_awesome) = (true, sup);
        }
        let inputs = &fx_inputs;
        let log = w.switches.log_is("on") || w.switches.log_is("rider");
        // the session's `Snowboarder` controller's switches
        let ops = ride.session.controllers.as_ref().map_or(&[][..], |c| c.fx.particles.as_slice());
        let switched = rider.switch(clock, ops, inputs);
        // `SSX_PARTICLES_LOG=on|rider`: the rider's switches with the ride step
        if !switched.is_empty() && log {
            info!(
                "particles: step {} ({:.2} s, rider at {:.1}): {}",
                ride.steps,
                ride.seconds(),
                ride.state.traj,
                switched.join(", ")
            );
        }
        rider_recs = rider.records(joints, inputs, weather.precipitation);
    }
    // the drop helicopter's: the records on the newest step's joints
    let mut heli_recs: Vec<Option<RecordView>> = Vec::new();
    if let (Some(ride), Some(h), Some(fx)) = (ride, heli, w.heli.as_mut()) {
        let entity = crate::ride::helicopter::drop_heli(ride);
        let inputs = SprayInputs {
            ao: entity.map_or(1.0, |e| e.world_ao),
            downwash_visual_strength: h.downwash.map_or(0.0, |d| d.visual_strength),
            ..SprayInputs::default()
        };
        let switched = fx.switch(clock, entity.map_or(&[][..], |e| e.particles.as_slice()), &inputs);
        // `SSX_PARTICLES_LOG=heli`
        if !switched.is_empty() && w.switches.log_is("heli") {
            info!("particles: step {} ({:.2} s), helicopter: {}", ride.steps, ride.seconds(), switched.join(", "));
        }
        heli_recs = fx.records(&h.newest, &inputs, weather.precipitation);
    }
    // the track's slots: the entities' controllers' switches, then the records
    w.track.switch(clock, dt, ride.map(|r| r.session.controllers.as_ref()));
    let track_inputs = spray_inputs.unwrap_or_default();
    let track_recs: Vec<RecordView> = (0..w.track.slots.len())
        .map(|i| {
            let blend = crate::particles::inputs::default_blend(
                w.track.slots[i].behaviour.as_deref(),
                &track_inputs,
                weather.precipitation,
            );
            w.track.record(i, blend)
        })
        .collect();
    // the avalanche trails (`MeshParticles_Apply` 0x82955578): switched and blended by the record's weight
    let owner_ao = track_inputs.ao.max(0.0);
    let trail_recs: Vec<RecordView> = match avalanche {
        Some(scene) => w
            .trails
            .iter_mut()
            .map(|t| {
                let c = &scene.sets[t.set].chunks[t.chunk];
                let active = t.start != -1.0 && t.stop == -1.0;
                if c.curr.shown {
                    if active {
                        t.blend = vec![(1, 1.0 - c.weight), (2, c.weight)];
                    } else {
                        (t.start, t.stop, t.blend) = (clock, -1.0, vec![(1, 1.0), (2, 0.0)]);
                    }
                } else if active {
                    (t.start, t.stop) = (-1.0, clock);
                }
                let entity = GlobalTransform::from(Transform {
                    translation: c.curr.position,
                    rotation: c.curr.rotation,
                    scale: Vec3::splat(c.curr.scale),
                });
                let (scale, rotation, position) = compose(&entity, &t.node);
                RecordView {
                    scale,
                    rotation,
                    position,
                    start: t.start,
                    stop: t.stop,
                    instant_off: false,
                    ao: owner_ao,
                    blend: t.blend.clone(),
                }
            })
            .collect(),
        None => Vec::new(),
    };
    // the geotags' bursts: the entities' `WorldLocation`s ∘ the node, the default blend, AO 1
    let geotag_blend = crate::particles::inputs::default_blend(None, &track_inputs, weather.precipitation);
    let geotag_recs = w.geotags.records(ride.and_then(|r| r.session.geotags.as_ref()), &geotag_blend);
    // the tombstones: the entities' positions ∘ the node, the default blend, AO 1
    let tombstone_recs = w.tombstones.records(ride.and_then(|r| r.session.tombstones.as_ref()), &geotag_blend, clock);
    // the scripts' placed effects (round modorders1): made, switched and let go at this update's clock, each record its
    // locator (the rider's joints of the newest step, or a world transform) ∘ its node, the default blend, AO 1 (a
    // build without the scripts places none)
    #[cfg(not(feature = "scripts"))]
    let scripted_recs = Vec::new();
    #[cfg(feature = "scripts")]
    let scripted_recs = match (scripts, big_root) {
        (Some(s), Some(root)) => {
            let bound = bound_records(w);
            let before = w.texture_names.len();
            let cx = super::scripted::Loader {
                root: &root.0,
                defs: &mut w.defs,
                names: &mut w.texture_names,
                arena: &mut w.arena,
            };
            for line in w.scripted.converge(&s.wanted, cx, clock, bound) {
                info!("particles: {line}");
            }
            load_new_textures(w, &root.0, before);
            let graph = rig.map(|r| r.anim.posed().1);
            let find = |name: &str| graph.and_then(|g| g.find(name));
            let joints = joints.as_deref().map(|records| super::scripted::RiderJoints { records, find: &find });
            let recs = w.scripted.records(joints, &geotag_blend);
            s.states = w.scripted.states(&w.arena);
            recs
        }
        _ => Vec::new(),
    };
    // the sun's record: the camera locator ∘ the node, started at clock 0
    let sun_rec = w.sun.as_ref().map(|sun| {
        let locator = JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: cam_pos + sun.dir * SUN_DISTANCE };
        let (scale, rotation, position) = rider::compose(&locator, &sun.node);
        let blend = crate::particles::inputs::default_blend(None, &track_inputs, weather.precipitation);
        RecordView { scale, rotation, position, start: 0.0, stop: -1.0, instant_off: false, ao: 1.0, blend }
    });
    // the query point (+0x10): the focus character's AITrajectory joint
    // PORT(choice): without a ride (fly camera) there is no focus character; the camera stands in (viewer-only); the
    // game always rides a character.
    let point = watched_at.unwrap_or_else(|| ride.map_or(cam_pos, |r| r.state.traj));
    let records = Records {
        trails: trail_recs,
        spray: spray_recs,
        bots: bot_recs,
        live: live_recs,
        streamed: streamed_recs,
        rider: rider_recs,
        heli: heli_recs,
        track: track_recs,
        sun: sun_rec,
        geotags: geotag_recs,
        tombstones: tombstone_recs,
        scripted: scripted_recs,
    };
    w.snapshots.push(&records, clock, point, weather, ride.map_or(0, |r| r.steps));
}

/// The frame's records whose owners the port draws every frame, on this frame's locators: the live racers' sprays on
/// their drawn `Board` (`ride/bots/live.rs` poses a network session's riders every frame from their samples) and the
/// sun's glare on the frame's camera (its locator 0x8295B328 reads the game camera of the update, which the frame's
/// camera interpolates). The records' switches, AO and blend stay the interpolated ones. The bots' sprays keep their
/// interpolated records, as the rider's: their pose blocks are drawn at the render clock between the same updates.
fn frame_locators(w: &ParticleState, records: &mut Records, src: Sources) {
    if let Some(drawn) = src.bots {
        for (s, recs) in w.live_sprays.pool.iter().zip(&mut records.live) {
            if let Some((_, board, _)) = s.rider.and_then(|id| drawn.live.sprays().find(|r| r.0 == id)) {
                relocate(&s.spray, recs, &board);
            }
        }
        // (a watcher's streamed riders are drawn between the steps too)
        for (k, (s, recs)) in w.streamed_sprays.iter().zip(&mut records.streamed).enumerate() {
            if let Some((_, board, _)) = drawn.streamed.sprays().find(|r| usize::from(r.0) == k) {
                relocate(&s.spray, recs, &board);
            }
        }
        let board = match w.watched_spray.rider {
            Some(Rider::Live(id)) => drawn.live.sprays().find(|r| r.0 == id),
            Some(Rider::Streamed(k)) => drawn.streamed.sprays().find(|r| usize::from(r.0) == k),
            Some(Rider::Bot(_)) | None => None,
        };
        if let (Some((_, board, _)), Some(spray)) = (board, w.spray.as_ref()) {
            relocate(spray, &mut records.spray, &board);
        }
    }
    if let (Some(sun), Some(rec)) = (&w.sun, records.sun.as_mut()) {
        let locator = JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: src.camera + sun.dir * SUN_DISTANCE };
        (rec.scale, rec.rotation, rec.position) = rider::compose(&locator, &sun.node);
    }
}

/// A racer's spray records moved to its drawn `Board`: each effect's locator composed again (0x824F15B0) and the
/// driver's apply of the effects that are on (0x829AF398: the carve turned to the spray, the trail lifted) on it.
fn relocate(spray: &Spray, recs: &mut [RecordView], board: &JointRecord) {
    let mut located: Vec<EffectRecord> = spray
        .effects
        .iter()
        .map(|e| {
            let (scale, rotation, position) = rider::compose(board, &e.node);
            EffectRecord { scale, rotation, position, ao: 0.0, blend: Vec::new() }
        })
        .collect();
    for (s, row) in spray.table.iter().enumerate() {
        for (k, e) in row.iter().enumerate() {
            if let Some(e) = e
                && spray.driver.is_on(s, k)
                && let Some(r) = located.get_mut(*e)
            {
                spray.driver.apply(k, r);
            }
        }
    }
    for (rec, l) in recs.iter_mut().zip(located) {
        (rec.scale, rec.rotation, rec.position) = (l.scale, l.rotation, l.position);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update(
    ride: Option<Res<Ride>>,
    time: Res<Time>,
    world: Option<ResMut<ParticleWorld>>,
    rig: Option<Res<RiderRig>>,
    big_root: Option<Res<ssx_bevy_render::lighting::BigRoot>>,
    cameras: Query<(&GlobalTransform, &Projection), With<GamePostCamera>>,
    lighting: Option<Res<ssx_bevy_render::lighting::GameLighting>>,
    avalanche: Option<Res<crate::avalanche::AvalancheScene>>,
    (shadow, mut shaded): (Option<Res<shadow_query::PlayerShadowQuery>>, ResMut<shadow_query::WatchedPoint>),
    bot_boards: Option<Res<crate::ride::bots::Bots>>,
    geotag_bursts: Option<ResMut<ssx_bevy_render::geotags::GeotagBursts>>,
    (heli, spectator): (
        Option<Res<crate::ride::helicopter::HeliVisual>>,
        Option<Res<crate::camera::spectator::Spectator>>,
    ),
    // API level 2 (modorders1)
    #[cfg(feature = "scripts")] mut scripts: Option<ResMut<super::scripted::ScriptEffects>>,
) {
    let Some(mut world) = world else { return };
    let world = &mut world.0;
    // the last frame's step is joined in its `Last` ([`finish`]): none is in flight here
    let Some(w) = world.settle() else { return };
    let Ok((camera, projection)) = cameras.single() else { return };
    let ride = ride.as_deref();
    // the rider's own effects once, as soon as the rider is in, where the level's loading thread did not load them
    // (`LoadedParticles::load_effects`; a particle world built again by `reload_world`)
    // `Docs/architecture/performance.md` §28.4
    // PORT(choice): the rider's effects and their textures load in the first frame with the rider, under the loading
    // screen; in the ride's first update they were part of a 64 ms particles update on the game thread when the
    // loading screen went (alps0101, development laptop, `trace_chrome`). They read the rig's names and the loadout
    // alone, and nothing else enters the effects' arena before them; the console's loading is not decoded.
    if let (Some(ride), Some(rig), Some(root), Some(l), false) =
        (ride, rig.as_deref(), &big_root, &lighting, w.rider_tried)
    {
        load_rider_effects(w, &root.0, l.disc_track(), rig, ride);
    }
    // the drop helicopter's effects: `DropHeli`'s particle tracks, the `.pbs`, once it is spawned (with the level),
    // where the level's loading thread did not load them
    // `Docs/architecture/performance.md` §33
    // PORT(choice): the helicopter's effects and their textures load in the first frame with the helicopter, after the
    // rider's, under the loading screen; in the ride's first update they took 57 ms of the game thread when the
    // loading screen went (`exp_siberia_boris_drop_4_trick`, a 111 ms first ride frame, development laptop,
    // `trace_chrome`). They read the helicopter's rig and particle nodes alone; the draws keep their order (the
    // effects' fixed order, then the depth sort, not the arena's sets); the console's loading is not decoded.
    if let (Some(h), Some(root), false) = (heli.as_deref(), &big_root, w.heli_tried) {
        load_heli_effects(w, &root.0, h);
    }
    let clip_from_view = projection.get_clip_from_view();
    let view_from_world = camera.to_matrix().inverse();
    let view = View {
        clip_from_world: clip_from_view * view_from_world,
        view_from_world,
        position: camera.translation(),
        forward: camera.forward().as_vec3(),
        tan_half_fov: (1.0 / clip_from_view.x_axis.x).min(1.0 / clip_from_view.y_axis.y),
    };
    let src = Sources {
        ride,
        rig: rig.as_deref(),
        bots: bot_boards.as_deref(),
        heli: heli.as_deref(),
        avalanche: avalanche.as_deref(),
        big_root: big_root.as_deref(),
        camera: view.position,
        spectator: spectator.as_deref(),
    };
    let updated = match manager_dt(w, ride, time.delta_secs()) {
        Some(dt) => {
            #[cfg(feature = "scripts")]
            manager_update(w, src, geotag_bursts, scripts.as_deref_mut(), dt);
            #[cfg(not(feature = "scripts"))]
            manager_update(w, src, geotag_bursts, dt);
            true
        }
        None => false,
    };
    // the render object's step (`ParticlesRenderObj_ConfigParticles` 0x82964448, the render pass 'SPE3' from
    // 0x82964E6C) every drawn frame of a ride, on the last two updates' records interpolated at the ride's render
    // clock; without a ride (the viewer's fly camera: no render clock) once per update, on its records
    // Docs/architecture/performance.md §32
    // PORT(choice): above the console's 60 Hz (`LoopRender` 0x8236DF08, presented every vertical blank) the step runs
    // every drawn frame as well, so the trails and the local-space effects stay on the joints drawn in each frame; the
    // emission counts follow the update rate as the game's count makes them (`Lynx_EmitBase_GetEmitCount` 0x82BAA688:
    // `fx_trickyflare_ribbon`'s rate 100 emits 100 a second at 30 Hz, 90 at 60 Hz, 144 at 144 Hz) and every frame pays
    // the step (0.56 ms a call on a compute thread on Mount Eddie, round perf-x1). The console never drew above 60.
    if ride.is_none() && !updated {
        return;
    }
    let Some(mut frame) = w.snapshots.frame(ride.map(Ride::render_steps)) else { return };
    frame_locators(w, &mut frame.records, src);
    let watched = w.watched_spray.rider.and_then(|id| sprayed(ride?, src.bots?).find(|r| r.0 == id)).map(|r| r.1.p);
    if shaded.0 != watched {
        shaded.0 = watched;
    }
    // the dynamic lights' entities: the session's controllers in a ride, else the track effects' own
    let controllers = match ride {
        Some(r) => r.session.controllers.as_ref(),
        None => w.track.offline.as_ref().map(|(c, _)| &**c),
    };
    // `ParticlesRenderObj_PickNearestLight` 0x82962588 every frame (0x829646D0) at the frame's query point; the pick
    // has its own random generator and state: picked before the Lynx step, as after it
    let global_light = w.light.as_mut().map_or_else(Default::default, |l| {
        l.pick(frame.point, &view.clip_from_world, view.position, view.tan_half_fov, controllers)
    });
    let light = lighting.map_or_else(GameLightUniform::viewer_default, |l| GameLightUniform::from_preset(&l));
    let player_shadow = crate::particles::inputs::player_shadow(shadow.as_deref());
    let (records, clock, weather) = (frame.records, frame.clock, frame.weather);
    // PORT(choice): the records' Lynx step (the instances' apply and update, the draws, their sort and the parameter
    // registry: everything that reads no other system's data) runs as a task of Bevy's compute pool beside the frame's
    // other systems, and `finish` joins it in `Last`, before the frame's extract: the same work in the same order on
    // the same state, so the same draws. Run in the system it held PostUpdate's later systems and command syncs
    // (visibility, the shadows' culling) behind it; the console's render object stepped its particles in its render
    // pass (0x82964E6C).
    world.spawn(move |w| {
        let draws = step(w, &records, &view, clock, player_shadow, weather, &global_light);
        Done { draws, light }
    });
}

/// The joined step's draws and lights into the frame's [`ParticleFrame`], before the frame's extract.
// PORT(choice): it runs on the main thread (`NonSendMarker`): a compute thread blocked on the step could be the one
// the step waits for; the console had no task pool.
pub(super) fn finish(
    _main_thread: NonSendMarker,
    world: Option<ResMut<ParticleWorld>>,
    mut frame_out: ResMut<ParticleFrame>,
) {
    let Some(mut world) = world else { return };
    if !world.0.pending() {
        return;
    }
    let world = &mut world.0;
    let Some(textures) = world.settle().map(|w| w.textures.clone()) else { return };
    let Some(done) = world.take_done() else { return };
    *frame_out =
        ParticleFrame { draws: Arc::new(done.draws), textures, light: done.light, serial: frame_out.serial + 1 };
}

/// The render object's step (0x82964448) on the frame's records: records → instances, Lynx's manager update, the
/// draws depth-sorted, the parameter registry, the draws as the render world uploads them.
fn step(
    w: &mut ParticleState,
    rec: &Records,
    view: &View,
    clock: f32,
    player_shadow: f32,
    weather: crate::particles::sim::Weather,
    global_light: &ParticleLight,
) -> FrameDraws {
    let _span = bevy::log::info_span!("particles step").entered();
    let cam_pos = view.position;
    let lynx_dt = (clock - w.last_render_time).clamp(-0.1, 0.1);
    let frame_dt = clock - w.last_render_time;
    let arena = &mut w.arena;
    for (t, rec) in w.trails.iter_mut().zip(&rec.trails) {
        let v = view.visibility(rec, &t.instance);
        t.instance.apply_record(rec, clock, frame_dt, v, arena);
    }
    if let Some(spray) = w.spray.as_mut() {
        for (e, rec) in spray.effects.iter_mut().zip(&rec.spray) {
            let v = view.visibility(rec, &e.instance);
            e.instance.apply_record(rec, clock, frame_dt, v, arena);
        }
    }
    for (spray, recs) in w.bot_sprays.iter_mut().zip(&rec.bots) {
        for (e, rec) in spray.effects.iter_mut().zip(recs) {
            let v = view.visibility(rec, &e.instance);
            e.instance.apply_record(rec, clock, frame_dt, v, arena);
        }
    }
    for (s, recs) in w.live_sprays.pool.iter_mut().zip(&rec.live) {
        for (e, rec) in s.spray.effects.iter_mut().zip(recs) {
            let v = view.visibility(rec, &e.instance);
            e.instance.apply_record(rec, clock, frame_dt, v, arena);
        }
    }
    for (s, recs) in w.streamed_sprays.iter_mut().zip(&rec.streamed) {
        for (e, rec) in s.spray.effects.iter_mut().zip(recs) {
            let v = view.visibility(rec, &e.instance);
            e.instance.apply_record(rec, clock, frame_dt, v, arena);
        }
    }
    if let Some(rider) = w.rider.as_mut() {
        for (e, rec) in rider.slots.iter_mut().zip(&rec.rider) {
            if let Some(rec) = rec {
                let v = view.visibility(rec, &e.instance);
                e.instance.apply_record(rec, clock, frame_dt, v, arena);
            }
        }
    }
    if let Some(heli) = w.heli.as_mut() {
        for (e, rec) in heli.slots.iter_mut().zip(&rec.heli) {
            if let Some(rec) = rec {
                let v = view.visibility(rec, &e.instance);
                e.instance.apply_record(rec, clock, frame_dt, v, arena);
            }
        }
    }
    for (s, rec) in w.track.slots.iter_mut().zip(&rec.track) {
        let v = view.visibility(rec, &s.instance);
        s.instance.apply_record(rec, clock, frame_dt, v, arena);
    }
    if let (Some(sun), Some(rec)) = (w.sun.as_mut(), &rec.sun) {
        let v = view.visibility(rec, &sun.instance);
        sun.instance.apply_record(rec, clock, frame_dt, v, arena);
    }
    for (s, rec) in w.geotags.slots.iter_mut().zip(&rec.geotags) {
        let v = view.visibility(rec, &s.instance);
        s.instance.apply_record(rec, clock, frame_dt, v, arena);
    }
    for (inst, rec) in w.tombstones.slots.iter_mut().zip(&rec.tombstones) {
        let v = view.visibility(rec, inst);
        inst.apply_record(rec, clock, frame_dt, v, arena);
    }
    #[cfg(feature = "scripts")]
    for (inst, rec) in w.scripted.apply(&rec.scripted) {
        let v = view.visibility(rec, inst);
        inst.apply_record(rec, clock, frame_dt, v, arena);
    }
    w.last_render_time = clock;
    w.frame = w.frame.wrapping_add(1);
    if lynx_dt > 0.0 {
        w.dt_smoothed = 0.5 * w.dt_smoothed + 0.5 * lynx_dt;
    }
    let ctx = Context {
        time_ms: (clock * 1000.0) as i32,
        dt: lynx_dt,
        frame: w.frame,
        dt_smoothed: w.dt_smoothed,
        camera: cam_pos,
        player_shadow,
        weather,
    };
    let mut instances: Vec<&mut EffectInstance> = Vec::new();
    if let Some(spray) = w.spray.as_mut() {
        instances.extend(spray.effects.iter_mut().map(|e| &mut e.instance));
    }
    for spray in &mut w.bot_sprays {
        instances.extend(spray.effects.iter_mut().map(|e| &mut e.instance));
    }
    for s in &mut w.live_sprays.pool {
        instances.extend(s.spray.effects.iter_mut().map(|e| &mut e.instance));
    }
    for s in &mut w.streamed_sprays {
        instances.extend(s.spray.effects.iter_mut().map(|e| &mut e.instance));
    }
    if let Some(rider) = w.rider.as_mut() {
        instances.extend(rider.slots.iter_mut().map(|e| &mut e.instance));
    }
    if let Some(heli) = w.heli.as_mut() {
        instances.extend(heli.slots.iter_mut().map(|e| &mut e.instance));
    }
    instances.extend(w.track.slots.iter_mut().map(|s| &mut s.instance));
    instances.extend(w.trails.iter_mut().map(|t| &mut t.instance));
    instances.extend(w.sun.as_mut().map(|s| &mut s.instance));
    instances.extend(w.geotags.slots.iter_mut().map(|s| &mut s.instance));
    if !rec.tombstones.is_empty() {
        instances.extend(w.tombstones.slots.iter_mut());
    }
    #[cfg(feature = "scripts")]
    instances.extend(w.scripted.instances());
    for inst in instances.iter_mut() {
        inst.update(&ctx, &mut w.rng, arena);
    }
    let mut bufs = DrawBuffers::default();
    // `SSX_FX_HIDE=name[,name…]`: those effects updated but not drawn (a debug switch)
    let hide = &w.switches.hide;
    for (i, inst) in instances.iter().enumerate() {
        if hide.iter().any(|n| *n == inst.def.name) {
            continue;
        }
        inst.draws(i, &ctx, view.forward, arena, &mut bufs);
    }
    drop(instances);
    sort_draws(&mut bufs.draws, &view.view_from_world);
    let draws = &bufs.draws;
    if w.switches.log_is("on") && w.frame.is_multiple_of(15) {
        // per effect: running instances / instances, particles in its sets, draws
        let mut per: std::collections::BTreeMap<&str, (usize, usize, std::collections::BTreeSet<usize>)> =
            Default::default();
        for s in &w.track.slots {
            let e = per.entry(s.instance.def.name.as_str()).or_default();
            e.0 += (s.instance.state == 0) as usize;
            e.1 += 1;
            e.2.extend(s.instance.sets.iter().copied());
        }
        let parts: Vec<String> = per
            .iter()
            .map(|(n, (r, t, sets))| {
                let p: usize = sets.iter().map(|&i| w.arena.sets[i].particles.len()).sum();
                format!("{n} {r}/{t} {p}")
            })
            .collect();
        // the bots' lod sprays: per bot the effects switched on and their particles
        let bots: Vec<String> = w
            .bot_sprays
            .iter()
            .map(|sp| {
                let on: Vec<String> = sp
                    .effects
                    .iter()
                    .filter(|e| e.start >= 0.0 && e.stop < 0.0)
                    .map(|e| e.instance.def.name.clone())
                    .collect();
                let p: usize = sp
                    .effects
                    .iter()
                    .flat_map(|e| e.instance.sets.iter())
                    .map(|&i| w.arena.sets[i].particles.len())
                    .sum();
                format!("[{}] {p}", on.join(" "))
            })
            .collect();
        info!(
            "particles t {clock:.2}: {} draws, precipitation {:.3}, wind {:.2} | {} | rider: {}{}{}",
            draws.len(),
            weather.precipitation,
            weather.wind,
            parts.join(", "),
            w.rider.as_ref().map_or_else(String::new, |r| r.summary(&w.arena)),
            w.heli.as_ref().map_or_else(String::new, |h| format!(" | helicopter: {}", h.summary(&w.arena))),
            if bots.is_empty() { String::new() } else { format!(" | bots: {}", bots.join(", ")) }
        );
        for d in draws {
            debug!(
                "  draw {} {}/{} half {} tonemap {} n {} aabb {:.1?}..{:.1?} age {} t {}",
                d.effect,
                d.render.shader,
                d.render.technique,
                d.half,
                d.tonemap,
                d.records.len(),
                d.aabb.0,
                d.aabb.1,
                d.age_max,
                d.time_now
            );
        }
    }
    crate::particles::render::frame_draws(&bufs, &mut w.registry, global_light, &w.textures, &mut w.unported)
}

/// `LynxRender_DepthSortQueue` 0x829B66B0: per effect run the AABB's centre depth key; sorted layer first, far → near.
fn sort_draws(draws: &mut Vec<Draw>, view_from_world: &Mat4) {
    let mut keyed: Vec<(i32, Draw)> = Vec::with_capacity(draws.len());
    let all = std::mem::take(draws);
    let mut iter = all.into_iter().peekable();
    while let Some(first) = iter.next() {
        let effect = first.effect;
        let mut run = vec![first];
        while iter.peek().is_some_and(|d| d.effect == effect) {
            run.push(iter.next().unwrap());
        }
        let (lo, hi) = run
            .iter()
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), d| (a.min(d.aabb.0), b.max(d.aabb.1)));
        let z = view_from_world.transform_point3((lo + hi) * 0.5).z;
        let d = (0.0005 * (200.0 - z)).clamp(0.0, 1.0);
        let key24 = ((1.0 - d) * 16_777_215.0) as i64 as u32 & 0x00FF_FFFF;
        for (j, draw) in run.into_iter().enumerate() {
            let key = ((draw.layer as u32 & 0xF) << 28) | (key24 << 4) | (j as u32 & 0xF);
            keyed.push((key as i32, draw));
        }
    }
    keyed.sort_by_key(|(k, _)| *k);
    draws.extend(keyed.into_iter().map(|(_, d)| d));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::pose;
    use ssx_physics::session::bots::spawner::{Row, Spawner};

    /// An entry sprays on its own streamed player's board and block only when its entity is a bot's (the hologram's
    /// row makes a ghost entity, which has no spray), and not without a spawner or with its player not drawn.
    #[test]
    fn a_racers_pool_entry_sprays_on_its_drawn_player_when_its_entity_is_a_bot() {
        let mut sp = Spawner::new();
        let row = |c: u32| Row { style: 0x1000_0000 | c, style_flag: 1, unk_08: 0, character: c };
        sp.install_rows(&[Row::ghost(), row(0xA1), row(0xB2), row(0xC3)]);
        sp.copy_rows();
        sp.spawn_entities();
        let board = |x: f32| JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: Vec3::new(x, 1.0, 0.0) };
        let (p0, p2, p3) = (pose(0.0), pose(2.0), pose(3.0));
        let drawn = || [(0u16, board(0.0), &p0), (2, board(2.0), &p2), (3, board(3.0), &p3)].into_iter();
        let source =
            |k: usize| entry_spray_source(Some(&sp), k, drawn()).map(|(b, p)| (b.p.x, p.trajectory_position[0]));
        assert_eq!(source(0), None, "the hologram's entry: a ghost entity");
        assert_eq!(source(1), None, "no player drawn");
        assert_eq!(source(2), Some((2.0, 2.0)));
        assert_eq!(source(3), Some((3.0, 3.0)));
        assert_eq!(entry_spray_source(None, 2, drawn()).map(|r| r.0.p), None, "no spawner");
        let unmade = Spawner::new();
        assert!(entry_spray_source(Some(&unmade), 2, drawn()).is_none(), "no entity made");
    }

    /// The spray an entry has is its bot entity's: a new one after the teardown destroyed the entity and the next
    /// `Racers_SpawnEntities` made it again, none for the hologram's ghost entity or while the entry has no entity.
    #[test]
    fn an_entrys_spray_belongs_to_its_bot_entity_and_a_destroyed_one_is_gone() {
        let mut sp = Spawner::new();
        let row = |c: u32| Row { style: 0x1000_0000 | c, style_flag: 1, unk_08: 0, character: c };
        sp.install_rows(&[Row::ghost(), row(0xA1), row(0xB2), row(0xC3)]);
        sp.copy_rows();
        assert_eq!(spray_entity(Some(&sp), 2), None, "no entity made");
        sp.spawn_entities();
        let first: Vec<Option<u32>> = (0..4).map(|k| spray_entity(Some(&sp), k)).collect();
        assert_eq!(first, [None, Some(1), Some(1), Some(1)], "the hologram's entry has no spray");
        sp.teardown();
        assert!((0..4).all(|k| spray_entity(Some(&sp), k).is_none()), "the entities destroyed");
        sp.spawn_entities();
        let again: Vec<Option<u32>> = (0..4).map(|k| spray_entity(Some(&sp), k)).collect();
        assert_eq!(again, [None, Some(2), Some(2), Some(2)], "new entities, new sprays");
        assert_eq!(spray_entity(None, 1), None, "no spawner");
        assert_eq!(spray_entity(Some(&sp), 4), None, "no entry");
    }
}
