//! The racers of a ride (`Docs/research/bots.md` §10, §12): the session's `BotRace` racers — bots and explore ghosts —
//! drawn as the game draws a `BotSnowboarderRef` (`Racers_Activate` 0x82501438, `Racers_SpawnEntities` 0x82503940),
//! the explore ghosts faded and glitched by `Racers_UpdateFade` ([`HoloFade`]); a racer of type 0 — the player's own
//! ghost — as the `GhostSnowboarderRef` hologram (0x825039A0).

use std::path::Path;

use anyhow::Result;
use bevy::camera::visibility::DynamicSkinnedMeshBounds;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::{
    App, Assets, Camera, ChildOf, Commands, Entity, FixedUpdate, GlobalTransform, Handle, Image, IntoScheduleConfigs,
    Mat4, Mesh, Mesh3d, MeshMaterial3d, Name, PostUpdate, Quat, Query, Res, ResMut, Resource, Time, Transform, Update,
    Vec3, Vec4, Visibility, With, World, info, resource_exists, warn,
};
use bevy::render::storage::ShaderBuffer;
use ssx_assets::anim_db::AssetDb;
use ssx_assets::content::characters::budget::RiderLooks;
use ssx_assets::content::characters::dress::LookChoice;
use ssx_assets::ghosts::{GhostAnimation, GhostRig, load_bot_model};
use ssx_content::{ContentId, Kind};
use ssx_physics::session::bots::{
    Bot, BotRace, FADE_STEP_S, RACER_POOL, RACER_SPHERE_RADIUS, RacerAlphaInputs, RacersView, racer_alpha,
};

use crate::rider::anim::{JointRecord, world_records};
use crate::rider::ghosts::Hologram;
use ssx_bevy_render::lighting::GameLighting;
use ssx_bevy_render::lighting::game::GameLightAssets;
use ssx_bevy_render::materials::character::{CharacterMaterial, RacerFrame};
use ssx_bevy_render::materials::ghost::{GhostFrame, GhostMaterial};
use ssx_bevy_render::objects::foreground::ForegroundMaterial;
use ssx_bevy_render::objects::material::ObjectMaterial;
use ssx_bevy_render::objects::{LoadedPart, MaterialHandle, part_from_mesh};
use ssx_bevy_render::ribbons::Ribbons;
use ssx_bevy_render::warm_up;

struct BotPart {
    label: String,
    part: LoadedPart,
    palette: Vec<usize>,
    inverse_binds: Vec<Mat4>,
}

pub(super) struct LoadedBot {
    name: &'static str,
    rig: GhostRig,
    anim: GhostAnimation,
    /// Per LOD of the character's game object its parts.
    lods: Vec<Vec<BotPart>>,
    /// The game object's `LODThresholds`, its model box (centre, half extents: `objects::model_box`) and the rig
    /// nodes in every LOD's palettes, which its render object's bounds read (`objects::game_object_bounds`).
    thresholds: Vec<f32>,
    model_box: (Vec3, Vec3),
    bound_joints: Vec<usize>,
    /// Per LOD the model's `character_headlamp_group` light nodes on rig joints.
    lamps: Vec<Vec<BotLamp>>,
    /// The replay's gear flags (bit 0 head lamp, bit 1 ice axe).
    gear_flags: u16,
    /// The ice axes' `PropInHands` ops on its rig (source, target, parent).
    axes: Vec<(usize, usize, usize)>,
    /// The request's racer type (+0x7C: 0 the own ghost, 1 a bot, 2 an explore ghost).
    racer_type: u32,
    /// Type 0: the `GhostSnowboarderRef` hologram (`Racers_SpawnEntities` 0x82503940: a racer whose game object is
    /// the null handle `[0x838C9C50]` takes the template "GhostSnowboarderRef", 0x8250398C…0x825039A0), its LODs in
    /// place of [`Self::lods`].
    hologram: Option<Hologram>,
    /// The request's tint (+0x74, ARGB), `Racer_SetTint`'s colour.
    tint: u32,
    /// Its own board: the game object's board with the design the racers' loadout gives it (`BotBoard`; `None`: the
    /// level's board, [`PendingBots`]).
    board: Option<LoadedPart>,
}

#[derive(Resource)]
pub struct PendingBots {
    /// Per request its racer (`None`: its model did not load, [`kept_visuals`]).
    bots: Vec<Option<LoadedBot>>,
    board: Option<LoadedPart>,
    /// The `AnimRig` float DOFs (the racers' NIS tracks, [`Bots`]).
    floats: Vec<String>,
    // resources (net6)
    /// The level's riders' decision with the bots taken (live racers are decided after it).
    riders: RiderLooks,
    // maps (net8)
    /// The disc track whose vault the racers' models are read from (`None`: `ge_attribdb` alone, a map's new track).
    vault_track: Option<String>,
    // round pipe2
    /// A network session's level: every look a live racer can be drawn with, by pipeline key ([`keys::racer_keys`]),
    /// drawn once at the level's start.
    keys: Option<std::sync::Arc<Vec<ssx_bevy_render::objects::keys::KeyedPart>>>,
}

/// A light node of the bot's game object on a rig joint (0x8297EAA8).
#[derive(Clone, Debug)]
struct BotLamp {
    joint: usize,
    local: JointRecord,
    light: ssx_assets::track_lights::SceneLight,
}

pub(super) struct BotVisual {
    name: &'static str,
    lamps: Vec<Vec<BotLamp>>,
    gear_flags: u16,
    lamp_on: bool,
    /// One entity per LOD, the thresholds, the model box and the bounds' joints ([`LoadedBot`]).
    lods: Vec<Entity>,
    thresholds: Vec<f32>,
    model_box: (Vec3, Vec3),
    bound_joints: Vec<usize>,
    lod: Option<usize>,
    wipeout_clips: Vec<String>,
    rig: GhostRig,
    anim: GhostAnimation,
    root: Entity,
    nodes: Vec<Entity>,
    board: Option<Entity>,
    axes: Vec<(usize, usize, usize)>,
    /// Its render state's last two pose blocks, the older first ([`snapshot::snapshot`]), and the frame's blend of them
    /// ([`snapshot::drawn`]).
    snapshots: [Option<snapshot::RacerSnapshot>; 2],
    drawn: Vec<JointRecord>,
    /// The ride step whose `BLN_TriggerWipeout` the graph took.
    trigger_step: Option<u64>,
    /// A character racer's frame buffer, which its parts' and board's materials bind (`hologlitchCollisionBlend`).
    frame: Option<RacerFrame>,
    /// A hologram's frame buffer, which its material binds (`TintColour`, `hologlitchCollisionBlend`).
    ghost: Option<GhostFrame>,
    racer_type: u32,
    /// The request's tint (ARGB).
    tint: u32,
    fade: HoloFade,
    /// The last fade update's `hologlitchCollisionBlend` ([`fade_step`]), which the frames write to its frame buffer.
    holo: Vec4,
    /// The last update's alpha (`Racers_UpdateFade` 0x82501BA0 → `Racer_SetTint` 0x824FD6A0, 0x82502230…0x82502244):
    /// `ssx_physics::session::bots::racer_alpha` of its type's fade; at most 2⁻²³ it is not drawn.
    alpha: f32,
    // smooth trails (pull request #168)
    /// Its pool entity's ribbon trail as the port lays it ([`ribbon_step`], [`trail::step`]).
    trail: trail::RacerTrail,
}

/// `Racers_UpdateFade` 0x82501BA0 for racer kinds 0 and 2, the part the draw holds: record flag 0x4 (on screen at the
/// last test), the seconds off screen +0x50 and the type's alpha; the fade itself is the racers manager's
/// (`ssx_physics::session::bots::RacerEntry`, 0x82501D6C…0x82501DA0). `hologlitchCollisionBlend` is drawn at
/// 0x82501FF4…0x82502184 (`Random_Range` 0x83150360; `bots.md` §12).
#[derive(Clone, Copy, Debug, Default)]
struct HoloFade {
    on_screen: bool,
    off_screen_s: f32,
    /// The entry's update count at the last update: a count not above it is a new activation.
    updates: u32,
    /// The last update's fade under the far and off-screen fades: the type's part of the racer's alpha
    /// ([`BotVisual::alpha`]).
    alpha: f32,
}

impl HoloFade {
    /// An activation's state: `Racers_Activate` 0x82501438 sets +0x50 = 0, and the candidates' scan (0x825022D0)
    /// wrote flag 0x4 from its on-screen test (0x82502620); no fade update in the update that activated it.
    fn activated(on_screen: bool) -> Self {
        Self { on_screen, ..Self::default() }
    }

    /// The on-screen test's part of an update (0x82501EA8…0x82501F4C): off screen, +0x50 restarts at 0 when the racer
    /// was on screen at the last test and counts `dt_s` on when it was not; flag 0x4 then takes the test.
    fn screen(&mut self, visible: bool, dt_s: f32) {
        if !visible {
            self.off_screen_s = if self.on_screen { 0.0 } else { self.off_screen_s + dt_s };
        }
        self.on_screen = visible;
    }

    /// One update's alpha and glitch of a racer of `racer_type` 0 or 2 with the entry's `fade` at the squared
    /// distance `d2`; `outnumbered`: the racers outnumber the manager's pool (0x82502068…0x825020A0); `random(max)` =
    /// `Random_Range(0, max)`.
    fn update(
        &mut self,
        racer_type: u32,
        fade: f32,
        d2: f32,
        outnumbered: bool,
        mut random: impl FnMut(f32) -> f32,
    ) -> Vec4 {
        let t = ((d2 - 4.0) / 12.0).clamp(0.0, 1.0);
        let x = 1.0 - (3.0 - 2.0 * t) * t * t;
        if racer_type == HOLOGRAM_RACER_TYPE {
            // type 0 (0x82501FF4…): faded out on the player (`[0x8203632C]` = 1/0.9), the glitch at random
            self.alpha = fade * ((d2 - 0.6) / 0.9).clamp(0.0, 1.0);
            return Vec4::new(x, random(0.7 * x), 0.0, 0.0);
        }
        let mut fade = fade;
        // type 2 while the racers outnumber the pool: on screen beyond 95 m (0x825020C8…0x825020E4), off screen by the
        // seconds off screen · 0.5 (0x825020F0…0x82502100), never above (0x82502104…0x82502120)
        let far =
            if self.on_screen { (d2 > 9025.0).then(|| (d2 - 9025.0) / 975.0) } else { Some(self.off_screen_s * 0.5) };
        if let Some(f) = far.filter(|_| outnumbered) {
            fade = fade.min(1.0 - f.clamp(0.0, 1.0));
        }
        self.alpha = fade;
        let y = (1.0 - fade).max(random(0.7 * x));
        Vec4::new(x, y, 0.0, 0.0)
    }
}

/// The racers' view of the game camera (`ssx_physics::session::bots::RacersView`): its transform and the aspect of
/// its projection.
// PORT(choice): the aspect of the port's game camera's projection (the window's); the console's camera view took the
// display mode's, 1280 / 720 widescreen or 960 / 720 (0x82EE83F0 → 0x82EEA5C0 → 0x82EE9B58), the only shapes it drew.
pub fn racers_view(camera: &Camera, at: &GlobalTransform) -> RacersView {
    let clip = camera.clip_from_view();
    let aspect = if clip.x_axis.x.abs() > 0.0 { clip.y_axis.y.abs() / clip.x_axis.x.abs() } else { 1.0 };
    RacersView::of_camera(at.translation(), at.forward().into(), at.up().into(), aspect)
}

impl BotVisual {
    /// The racers update in which a racer of kind 0 or 2 holds an entry of `fade` after `updates` updates (0: the
    /// update that activated it, whose candidates' scan took the on-screen test `visible`): else `Racers_UpdateFade`'s
    /// on-screen test, then its alpha and glitch at the squared distance `d2` from the player, the glitch's
    /// `Random_Range` draws on `rng`.
    fn fade_update(
        &mut self,
        updates: u32,
        fade: f32,
        visible: bool,
        d2: f32,
        racers: usize,
        rng: &mut dyn ssx_assets::career::random::GameRandom,
    ) {
        if updates == 0 || updates <= self.fade.updates {
            self.fade = HoloFade::activated(visible);
            if updates == 0 {
                return;
            }
        }
        self.fade.updates = updates;
        self.fade.screen(visible, FADE_STEP_S);
        self.holo = self.fade.update(self.racer_type, fade, d2, racers > RACER_POOL, |max| rng.range_f(0.0, max));
    }
}

impl BotVisual {
    /// The alpha a racers update hands `Racer_SetTint` 0x824FD6A0 for the racer `b` (0x82502230…0x82502244): the type's
    /// fade for the racer types 0 and 2 ([`HoloFade`]), else 1, under `ssx_physics::session::bots::racer_alpha` with the
    /// race clock its entry last read; `in_nis`: a scene binds it as `Ghost1`.
    fn racer_alpha(&self, b: &Bot, inputs: RacerAlphaInputs, in_nis: bool) -> f32 {
        let fade = if matches!(self.racer_type, 0 | 2) { self.fade.alpha } else { 1.0 };
        let clock_ms = b.entry.map_or(0, |e| e.race_clock_ms);
        racer_alpha(self.racer_type, fade, inputs, in_nis, clock_ms)
    }
}

/// `Racers_UpdateFade`'s reads of the racers manager, the player's game state and the game mode (`racer_alpha`).
fn alpha_inputs(ride: &crate::ride::Ride, race: &BotRace) -> RacerAlphaInputs {
    let intro = ride.state.start.as_ref().and_then(|l| l.intro.as_ref());
    let own = RacerAlphaInputs {
        ready_gate: race.ready_gate,
        world_render_disabled: ride.world_hidden,
        outro_active: intro.is_some_and(|i| i.outro_active()),
        explore: race.explore_mode,
    };
    if ride.stream_with_camera { WATCHER_INPUTS } else { own }
}

// PORT(choice): a spectator's own ride waits at its start (its race clock 0, its intro's scenes still to come, so its
// ready loop, which opens the racers' gate +0xB8, not reached for seconds), so the tests of the player's own state would
// hide the very riders it watches: none of them holds while the camera is away from the own rider
// (`stream_with_camera`); the console had no spectator.
const WATCHER_INPUTS: RacerAlphaInputs =
    RacerAlphaInputs { ready_gate: true, world_render_disabled: false, outro_active: false, explore: false };

/// The ride's simulation phases the racers' fades have run: its steps (from 0 again after a restart) and its paused
/// frames ([`crate::ride::PausedFrames`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FadeClock {
    steps: u64,
    paused: u64,
}

impl FadeClock {
    /// The phases run since the last call, the ride now at `steps` steps (fewer than before: restarted) and `paused`
    /// paused frames.
    fn advance(&mut self, steps: u64, paused: u64) -> u64 {
        let new = if steps >= self.steps { steps - self.steps } else { steps };
        let new = new + paused.saturating_sub(self.paused);
        *self = FadeClock { steps, paused };
        new
    }
}

/// `Racers_UpdateFade` 0x82501BA0 once per execution of the game's simulation phase (`FUN_823D18B8`, at 0x823D1A98
/// through 0x824BB788 → 0x824B52B0 → 0x82502958): in every step and in a pause too (the pause byte +0x22 zeroes the
/// phase's dt and skips another call, 0x823D18D0 / 0x823D19F0, not this one), not once per rendered frame. Each update
/// counts +0x40, fades and draws its glitch from the global generator (`bots.md` §12).
// PORT(choice): no update while the port holds its ride before the level is up (the port loads asynchronously and
// takes the ride's first step when its level is there); the console's `FSGameSimulationBE_Step` 0x823D2DF0 runs the
// fades from its level-start branch too (+0x21 = 1, 0x823D2F70), which polls the game mode's ready query (0x8239A550 →
// slot +0x30: 0x8247E0F8 in modes 0, 1 and 2, words 0x82024738 / 0x82028828 / 0x8202CFB0; 0x82420D18 in the Global
// Event mode 3, word 0x8201E868, true once +0x3F8 is set; whose readiness spawns the racers: `Racers_SpawnEntities`
// 0x82503940) at the simulation's rate for as long as the console's loading takes.
fn fade_step(
    ride: Option<Res<crate::ride::Ride>>,
    paused: Option<Res<crate::ride::PausedFrames>>,
    bots: Option<ResMut<Bots>>,
    cameras: Query<(&Camera, &GlobalTransform), ssx_bevy_core::model_view::GameCamera3d>,
) {
    let (Some(ride), Some(mut bots)) = (ride, bots) else { return };
    let Some(race) = ride.session.bots.as_ref() else { return };
    let phases = bots.faded.advance(ride.steps, paused.map_or(0, |p| p.0));
    // the racers' view (`FUN_824FD540`) of the game camera; without one there is no view to test against
    let Some(view) = cameras.iter().find(|(c, _)| c.is_active).map(|(c, t)| racers_view(c, t)) else { return };
    // every racer the racers manager holds: the bots, the live racers and the streamed players (the far fade's gate)
    let racers = race.bots.len() + bots.live.drawn() + bots.streamed.drawn();
    let Bots { list, rng, live, streamed, .. } = &mut *bots;
    for phase in 0..phases {
        // each phase's racers update counted one update of every entry: the count at this phase
        let behind = u32::try_from(phases - 1 - phase).unwrap_or(u32::MAX);
        // the streamed players' entries first: their records' keys are below the racers' in the map
        if let Some(sp) = race.spawner.as_ref() {
            streamed.fade_step_streamed(sp, (ride.state.traj, &view, behind), racers, rng);
        }
        // the racers that hold an entry, in record order (the active map +0x18 is sorted by record id)
        for (k, v) in list.iter_mut().enumerate() {
            let (Some(v), Some((_, b))) = (v.as_mut(), race.request_racer(k)) else { continue };
            let Some(e) = b.entry.filter(|_| matches!(v.racer_type, 0 | 2)) else { continue };
            let Some(updates) = e.updates.checked_sub(behind) else { continue };
            // the entity's transform (0x82501EA8: the interface's vt+0x14), the racer entity's position
            let at = b.position;
            let visible = view.sees(at, RACER_SPHERE_RADIUS);
            v.fade_update(updates, e.fade, visible, b.position.distance_squared(ride.state.traj), racers, rng);
        }
        // a network session's live racers after the bots (the same draws of the hologlitch's generator follow theirs)
        live.fade_step(ride.state.traj, &view, racers, rng);
    }
}

/// The phases the ribbons have run: the level's run their entities belong to ([`crate::ride::Ride::run`]), its steps
/// and paused frames, and the race flags as the last step left them (the event service's +0x28…+0x2A).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RibbonClock {
    run: Option<u32>,
    steps: u64,
    paused: u64,
    flags: [bool; 3],
}

/// The racers' ribbons once per execution of the simulation phase, after its fades ([`fade_step`]). A step first runs
/// the frame head's controllers (`FMGameScripting` 0x82379D40 → the entity manager 0x82D3DB98, before
/// `GhostManager_Update` 0x823D314C): each racer's `RibbonTrailTrack` on the race flags as the step before left them,
/// the loop's step as its `dt`; a paused frame runs no frame head (`Session::paused_frame`). Every phase then takes the
/// racer's render record (`RenderObjStateMgr_UpdateAllSlot14` 0x829E68E0 at 0x823D1AB4, after the racers update's
/// `Racer_SetTint`): visible while its alpha is above 2⁻²³ (an offline racer's flag `r25` is 1), `ribbonColour` its
/// tint and alpha. A racer without a pool entity has no ribbon. A restart builds the level's entities anew, so every
/// racer starts with a new trail (`RibbonTrail` 0x8294CEE8); the rewind touches none (the tracks run on, `bots.md`
/// §17). Each racer's [`trail::step`] lays the port's trail where the console's track added the racer's
/// `AITrajectory` point to its rings, and its record holds the track's time where the console's held the points of
/// `GetPoints(0x80)`.
fn ribbon_step(
    ride: Option<Res<crate::ride::Ride>>,
    paused: Option<Res<crate::ride::PausedFrames>>,
    bots: Option<ResMut<Bots>>,
) {
    let (Some(ride), Some(mut bots)) = (ride, bots) else { return };
    let Some(race) = ride.session.bots.as_ref() else { return };
    let paused = paused.map_or(0, |p| p.0);
    let Bots { list, points, ribbons, .. } = &mut *bots;
    if ribbons.run != Some(ride.run()) {
        for v in list.iter_mut().flatten() {
            v.trail = trail::RacerTrail::default();
        }
        // the event service's flags start cleared with the run (0x823D6618)
        *ribbons = RibbonClock { run: Some(ride.run()), steps: 0, paused, flags: [false; 3] };
    }
    // (fixed_step and frame_step take one step or one paused frame each: one phase per call)
    let steps = ride.steps.saturating_sub(ribbons.steps);
    let phases = steps + paused.saturating_sub(ribbons.paused);
    (ribbons.steps, ribbons.paused) = (ride.steps, paused);
    if phases == 0 {
        return;
    }
    let ghost = ride.state.start.as_ref().and_then(|l| l.intro.as_ref()).and_then(|i| i.ghost()).is_some();
    let inputs = alpha_inputs(&ride, race);
    // smooth trails (pull request #168): what the racers' trails are laid with
    let laying = trail::TrailStep {
        race,
        inputs,
        ghost,
        steps,
        ride_steps: ride.steps,
        flags: ribbons.flags,
        collision: &ride.world().collision,
    };
    // PORT(choice): only the session's racers (bots, explore rivals, the own ghost) carry a ribbon, the live racers (a
    // network session's riders, `live`) none: the console hides a networked record's ribbon in its type-2 branch
    // (`Racers_UpdateFade` 0x82501BA0 ANDs its flag r25 with the record's remote bit clear at 0x825020C0, and
    // `Racer_SetTint` 0x824FD6A0 hands r25 on as the ribbon's visibility) and has no live racers of the port's kind.
    for (k, v) in list.iter_mut().enumerate() {
        let Some(v) = v.as_mut() else { continue };
        trail::step(v, k, points.get(k).copied().flatten(), &laying);
    }
    ribbons.flags = ride.session.objectives.as_ref().map_or([false; 3], |o| o.runner.events.flags);
}

/// The racers' ribbons this frame ([`ssx_bevy_render::ribbons::RibbonDraws`]): each racer's last two records
/// interpolated (0x82FDA0C8) at the render clock's place between their steps, the fraction the racers' pose blocks are
/// drawn at ([`snapshot::drawn`]), and its trail at their time with its head on the drawn racer ([`trail::draw`]).
fn ribbon_draws(
    ride: Option<Res<crate::ride::Ride>>,
    bots: Option<Res<Bots>>,
    draws: Option<ResMut<ssx_bevy_render::ribbons::RibbonDraws>>,
) {
    let (Some(ride), Some(bots), Some(mut draws)) = (ride, bots, draws) else { return };
    let lag = (ride.steps as f32 / ssx_physics::SIM_HZ - ride.render_time).max(0.0);
    let t = 1.0 - (lag * ssx_physics::SIM_HZ).clamp(0.0, 1.0);
    // smooth trails (pull request #168): each racer's trail at the records' time, the points' allocations kept
    draws.racers.resize_with(bots.list.len(), || None);
    for (k, (slot, v)) in draws.racers.iter_mut().zip(&bots.list).enumerate() {
        let Some(v) = v.as_ref() else {
            *slot = None;
            continue;
        };
        let mut d = slot.take().unwrap_or_default();
        trail::draw(v, t, bots.trajectories.get(k).copied().flatten(), &mut d);
        *slot = Some(d);
    }
}

#[derive(Resource)]
pub struct Bots {
    /// Per request its racer (`None`: its model did not load).
    list: Vec<Option<BotVisual>>,
    /// Each bot's `Board` joint record of the newest update (`None`: not drawn): its `lod_snowspray` effects' locator
    /// (`EntityPoseLocation` 0x82995FA0 reads the animation's pose, not the drawn block).
    pub boards: Vec<Option<JointRecord>>,
    /// Each bot's `AITrajectory` record of the newest update: its entity's animation record (+0x20) that the next
    /// frame head's `RibbonTrailTrack` reads (0x8292D9D8, [`trail::step`]).
    points: Vec<Option<JointRecord>>,
    /// Each bot's drawn `AITrajectory` record this frame: its trail's head ([`trail::draw`]), the viewer's bot camera.
    pub trajectories: Vec<Option<JointRecord>>,
    /// The simulation phases the pose blocks were taken in ([`snapshot::snapshot`]).
    snapped: Option<snapshot::SnapClock>,
    /// The NIS bundles a binding's `Ghost1` plays from (the binding's name) and the `AnimRig` float DOFs.
    nis_db: Option<(String, std::sync::Arc<AssetDb>)>,
    floats: Vec<String>,
    /// The `Random_Range` draws of the explore ghosts' hologlitch: the game's global generator.
    rng: ssx_assets::career::random::GlobalRandom,
    /// The simulation phases the racers' fades have run ([`fade_step`]).
    faded: FadeClock,
    /// The phases the racers' ribbons have run ([`ribbon_step`]).
    ribbons: RibbonClock,
    /// The board's mesh and material the racers share (live racers spawned later take it too).
    board_mesh: Option<(Handle<Mesh>, Handle<CharacterMaterial>)>,
    /// A network session's live racers (`live`).
    pub live: live::LiveVisuals,
    /// The players BigWorld streams into a Global Event ride: the spawner's entries their records hold
    /// (`live::LiveVisuals::update_streamed`), by entry.
    pub streamed: live::LiveVisuals,
    // maps (net8)
    /// [`PendingBots::vault_track`]: where the live racers that join later read their models.
    vault_track: Option<String>,
}

/// The viewer's `SSX_BOT_CAM=K,DX,DY,DZ` (`ssx_bevy_core::world_bridge::ViewerCamera::bot`): the fly camera at bot K's
/// drawn trajectory point plus this offset.
#[derive(Resource)]
struct BotCam(usize, Vec3);

fn follow_bot(
    cam: Res<BotCam>,
    bots: Option<Res<Bots>>,
    mode: Option<Res<crate::camera::CameraMode>>,
    mut cameras: Query<&mut Transform, With<crate::camera::FlyCam>>,
) {
    let (Some(bots), Some(mode)) = (bots, mode) else { return };
    let Some(Some(at)) = bots.trajectories.get(cam.0) else { return };
    if *mode != crate::camera::CameraMode::Fly {
        return;
    }
    let target = at.p + Vec3::Y;
    for mut t in &mut cameras {
        *t = Transform::from_translation(target + cam.1).looking_at(target, Vec3::Y);
    }
}

pub type Loaded = PendingBots;

impl PendingBots {
    /// The racers' parts' and boards' textures and the level's board's into the level's queue before its spawn.
    pub fn queue_images(&mut self, uploads: &mut ssx_bevy_render::uploads::LevelUploads, images: &mut Assets<Image>) {
        for bot in self.bots.iter_mut().flatten() {
            for p in bot.lods.iter_mut().flatten() {
                p.part.queue_images(uploads, images);
            }
            if let Some(b) = bot.board.as_mut() {
                b.queue_images(uploads, images);
            }
        }
        if let Some(b) = self.board.as_mut() {
            b.queue_images(uploads, images);
        }
    }
}

/// The racers' spawn and update in `PostUpdate` (a network session sets its racers' view time before it).
#[derive(bevy::ecs::schedule::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RacersDrawSet;

mod draw;
// round pipe2
mod keys;
pub mod live;
mod snapshot;
// smooth trails (pull request #168)
mod trail;

use draw::{FrameFacts, RacerDraw};

/// Registers the bots' spawn (at `LevelStartup`) and their update.
pub fn register(app: &mut App) {
    app.add_systems(ssx_bevy_core::level_scope::LevelStartup, spawn.run_if(resource_exists::<PendingBots>))
        // round pipe2: a network session's racers' pipelines made with the level
        .add_systems(ssx_bevy_core::level_scope::LevelStartup, warm_keys.run_if(resource_exists::<PendingBots>))
        .add_systems(
            PostUpdate,
            // (the live racers' spawner takes the level's light assets: in a level with racers only)
            (live::spawn_live.run_if(resource_exists::<Bots>).run_if(resource_exists::<GameLightAssets>), update)
                .chain()
                .in_set(RacersDrawSet)
                .before(bevy::transform::TransformSystems::Propagate)
                .before(ssx_bevy_render::lighting::local::DynamicLightsUpload),
        )
        // the fades after the ride's step: the fixed clock's in `FixedUpdate`, the screenshot clock's in `Update`; the
        // ribbons after them (the records take the alpha the fades left), the pose blocks last (their draw flag the
        // fades', the ribbons' step reading the entity points the update before left)
        .add_systems(
            FixedUpdate,
            (fade_step, ribbon_step.run_if(resource_exists::<Ribbons>), snapshot::snapshot)
                .chain()
                .after(ssx_bevy_core::ride_shared::RideStepSet)
                .run_if(resource_exists::<Bots>),
        )
        .add_systems(
            Update,
            (fade_step, ribbon_step.run_if(resource_exists::<Ribbons>), snapshot::snapshot)
                .chain()
                .after(ssx_bevy_core::ride_shared::RideStepSet)
                .run_if(resource_exists::<Bots>),
        )
        .add_systems(
            PostUpdate,
            ribbon_draws
                .in_set(RacersDrawSet)
                .after(update)
                .before(bevy::transform::TransformSystems::Propagate)
                .run_if(resource_exists::<Ribbons>),
        )
        .add_systems(
            PostUpdate,
            follow_bot
                .after(update)
                .before(bevy::transform::TransformSystems::Propagate)
                .run_if(resource_exists::<BotCam>),
        );
    ssx_bevy_core::level_scope::scoped::<PendingBots>(app);
    ssx_bevy_core::level_scope::scoped::<ssx_bevy_core::ride_shared::RideBotsPending>(app);
    ssx_bevy_core::level_scope::scoped::<BotCam>(app);
    ssx_bevy_core::level_scope::scoped::<Bots>(app);
    ssx_bevy_render::ribbons::register(app);
}

/// Inserts the loaded bots; their head lamps take dynamic local-light records of their own.
pub fn insert(world: &mut World, loaded: Loaded) {
    let lamps: u32 = loaded.bots.iter().flatten().map(|b| b.lamps.iter().map(Vec::len).max().unwrap_or(0) as u32).sum();
    if let Some(mut reserve) = world.get_resource_mut::<ssx_bevy_render::lighting::local::DynamicLightReserve>() {
        reserve.0 += lamps;
    }
    world.insert_resource(loaded);
    // the ribbons' startup spawns theirs with the racers (`ssx_bevy_render::ribbons`, below this layer)
    world.insert_resource(ssx_bevy_core::ride_shared::RideBotsPending);
    if let Some((k, offset)) = world.get_resource::<ssx_bevy_core::world_bridge::ViewerCamera>().and_then(|v| v.bot) {
        world.insert_resource(BotCam(k, offset));
    }
}

/// Loads the racers of the ride's `BotRace` (any thread): each racer stands where its session's racer does (its idle
/// at its start slot until its first pose block, `ssx_physics::session::bots::StartIdle`).
///
/// `riders` is the level's riders' decision so far (the player's rider): the bots' characters are taken after it in
/// slot order (`content.md` §17.10).
pub fn load_level(
    big_root: Option<&Path>,
    track: &str,
    ride: &crate::ride::Ride,
    riders: Option<&RiderLooks>,
) -> Option<Loaded> {
    let root = big_root?;
    let race = ride.session.bots.as_ref()?;
    let mut loaded = loaded_racers(root, Some(track), race, riders)?;
    // round pipe2: a network session's other players join as live racers, mid-ride
    if ride.live.is_some() {
        loaded.keys = Some(keys::racer_keys(root, Some(track), &loaded.riders));
    }
    Some(loaded)
}

// an added event on a package's map (modevents1, Part C)
/// [`load_level`] on a map's level: the racers stand in the map's spawns (the session's racers' idles take the
/// level's `World::starts` entry: a rival starts in the slot its row's `startingidx` names, `GameMode_BuildBotRequests`
/// 0x8247EE5C, `bots.md` §1), their models read from `vault_track` (a layout's base drop's track; `None` on a new track:
/// `ge_attribdb` alone, as the live racers').
pub fn load_map_level(
    big_root: &Path,
    vault_track: Option<&str>,
    ride: &crate::ride::Ride,
    riders: Option<&RiderLooks>,
) -> Option<Loaded> {
    let race = ride.session.bots.as_ref()?;
    loaded_racers(big_root, vault_track, race, riders)
}

/// The racers of `race`, logged (`None`: they did not load, the reason logged).
fn loaded_racers(
    root: &Path,
    track: Option<&str>,
    race: &ssx_physics::session::bots::BotRace,
    riders: Option<&RiderLooks>,
) -> Option<Loaded> {
    // one racer per request (`BotRace::requests`): the own ghost's request without its ghost too, which a restart can
    // load (a hologram, whose gear flags light no lamp: it has none)
    let requests: Vec<_> = (race.requests().into_iter().enumerate())
        .map(|(k, r)| (r, race.request_racer(k).map_or(0, |(_, b)| b.replay.header.gear_flags)))
        .collect();
    let loaded = match load(root, track, &requests, riders) {
        Ok(l) => l,
        Err(e) => {
            warn!("bots unavailable: {e:#}");
            return None;
        }
    };
    for (k, b) in loaded.bots.iter().enumerate() {
        let Some(b) = b else { continue };
        let parts: Vec<usize> = b.lods.iter().map(Vec::len).collect();
        let nodes = b.lamps.iter().map(Vec::len).max().unwrap_or(0);
        for l in b.lamps.first().into_iter().flatten() {
            info!("bots: {} head lamp node on joint {}: {:?}", b.name, l.joint, l.light);
        }
        // the raised start slot its session's racer idles at
        let start = race.request_racer(k).and_then(|(_, r)| r.idle.as_ref()).map(|i| i.frame().0);
        info!(
            "bots: {} (parts per LOD {parts:?}, head lamp nodes {nodes}, gear flags {:#x}, start {start:?})",
            b.name, b.gear_flags
        );
    }
    Some(loaded)
}

fn load(
    root: &Path,
    track: Option<&str>,
    requests: &[(ssx_physics::session::bots::BotRequest, u16)],
    riders: Option<&RiderLooks>,
) -> Result<PendingBots> {
    let floats = ssx_assets::rig_anim::float_dofs(root)?;
    let db = AssetDb::load(root, &[ssx_assets::rig_anim::RIG_BUNDLE])?;
    // the bots' looks: a package's look of a bot's character where the riders' decision takes it (a hologram racer
    // wears no character)
    let characters: Vec<_> = requests.iter().filter(|(r, _)| r.racer_type != HOLOGRAM_RACER_TYPE).collect();
    let names: Vec<&'static str> =
        characters.iter().map(|(r, _)| ssx_physics::session::bots::character_name(r.character)).collect();
    let ids: Vec<ContentId> =
        names.iter().filter_map(|n| ContentId::new(ssx_content::BASE_NAMESPACE, Kind::Character, n).ok()).collect();
    let content = ssx_assets::content::GameContent::of(root);
    let before = riders.cloned().unwrap_or_default();
    let (riders, looks) = if ids.len() == names.len() {
        content.more_rider_looks(&before, &ids)
    } else {
        (before, vec![LookChoice::Disc; names.len()])
    };
    // each racer's look in the requests' order, then the racers side by side (`load_pool::ordered`: the same racers)
    let mut characters = names.into_iter().zip(looks);
    let jobs: Vec<_> = requests
        .iter()
        .map(|(r, gear_flags)| (r, *gear_flags, (r.racer_type != HOLOGRAM_RACER_TYPE).then(|| characters.next())))
        .collect();
    let src = RacerSources { root, track, db: &db, floats: &floats };
    let built = ssx_bevy_core::load_pool::ordered("bots", &jobs, |(r, gear_flags, look)| match look {
        None => load_hologram_racer(&src, *gear_flags, r.tint),
        Some(look) => {
            let Some((name, look)) = look else { anyhow::bail!("a racer's look") };
            let mut bot = load_racer_as(&src, name, *gear_flags, r.racer_type, look, None)?;
            bot.tint = r.tint;
            Ok(bot)
        }
    });
    let what = |k: usize| match requests.get(k) {
        Some((r, _)) if r.racer_type == HOLOGRAM_RACER_TYPE => "a hologram racer".to_string(),
        Some((r, _)) => ssx_physics::session::bots::character_name(r.character).to_string(),
        None => String::new(),
    };
    let bots = kept_visuals(built, what);
    let board = crate::rider::visual::load_board(root, track).ok().map(crate::rider::visual::LoadedBoard::into_part);
    Ok(PendingBots { bots, board, floats, riders, vault_track: track.map(str::to_string), keys: None })
}

/// Each request's racer as loaded, a racer whose model did not load `None` (logged with `what` of its request): the
/// others are drawn, the race is unchanged.
// PORT(choice): a racer whose model does not load (a package's rival on a map, a mod's character) is not drawn and the
// reason is logged; the other racers are drawn and its replay races and ranks as before (the race does not read the
// visuals). The console's racers are the disc's, whose models always load.
fn kept_visuals<T>(built: Vec<Result<T>>, what: impl Fn(usize) -> String) -> Vec<Option<T>> {
    let kept = built.into_iter().enumerate().map(|(k, b)| match b {
        Ok(b) => Some(b),
        Err(e) => {
            // named before the log line, whose arguments a filtered level never reads
            let name = what(k);
            warn!("bots: racer {k} ({name}) is not drawn: {e:#}");
            None
        }
    });
    kept.collect()
}

// maps (net8)
/// The racers of a network session on a map (`multiplayer.md` §11.6): no bot (a map has no event's rivals), the other
/// riders as live racers — their board and float DOFs, their models read from `vault_track` (a layout's base drop's
/// track; `None` on a new track: `ge_attribdb` alone, as the player's rider); `riders`: the level's riders' decision
/// (the player's rider), which the live racers' looks continue.
pub fn load_live_only(big_root: &Path, vault_track: Option<&str>, riders: Option<&RiderLooks>) -> Option<Loaded> {
    let floats = match ssx_assets::rig_anim::float_dofs(big_root) {
        Ok(f) => f,
        Err(e) => {
            warn!("live racers unavailable: {e:#}");
            return None;
        }
    };
    let board = match crate::rider::visual::load_board(big_root, vault_track) {
        Ok(b) => Some(b.into_part()),
        Err(e) => {
            warn!("live racers: the board is not drawn: {e:#}");
            None
        }
    };
    info!("live racers: none loaded yet, their models from {}", vault_track.unwrap_or("ge_attribdb"));
    let riders = riders.cloned().unwrap_or_default();
    // round pipe2: every look a live racer can be drawn with, by pipeline key
    let keys = Some(keys::racer_keys(big_root, vault_track, &riders));
    Some(PendingBots { bots: Vec::new(), board, floats, riders, vault_track: vault_track.map(str::to_string), keys })
}

/// What every racer of a level loads from: the archives' root, the track, the rig bundle and the float DOFs.
#[derive(Clone, Copy)]
pub(super) struct RacerSources<'a> {
    pub root: &'a Path,
    // maps (net8): `None` on a map's new track (`ssx_assets::ghosts::load_bot_model`)
    pub track: Option<&'a str>,
    pub db: &'a AssetDb,
    pub floats: &'a [String],
}

/// One part of a racer's LOD before it is built.
struct RacerPart {
    label: String,
    mesh: ssx_content::model::Mesh,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    palette: Vec<usize>,
    inverse_binds: Vec<Mat4>,
    material: ssx_content::material::MaterialDef,
}

/// The racer type drawn as the `GhostSnowboarderRef` hologram (`Racers_Activate` 0x82501438 binds a character's
/// game object for the types 1 / 2 only, 0x8250148C…0x825014F8; the own ghost's request, `own_ghost_request`, and a
/// bot event's generic row, `bot_requests`).
const HOLOGRAM_RACER_TYPE: u32 = 0;

/// A racer of type 0: the `GhostSnowboarderRef` hologram ([`Hologram`], every LOD of `ghost_gameobject`), posed by the
/// ghost actor's layers (`GhostAnimation::new`, as the viewer's holograms), no lamps, no separate board (the model's
/// `ghost_snowboard` parts).
fn load_hologram_racer(src: &RacerSources, gear_flags: u16, tint: u32) -> Result<LoadedBot> {
    let RacerSources { root, track, db, floats } = *src;
    let hologram = Hologram::load(root, track)?;
    for p in &hologram.model.problems {
        info!("hologram racer model: {p}");
    }
    let (anim, problems) = GhostAnimation::new(root, db, &hologram.info.ghost, floats)?;
    for p in problems {
        info!("hologram racer animation: {p}");
    }
    let model_box = ssx_bevy_render::objects::model_box(hologram.model.parts().iter().filter_map(|p| p.mesh.bounds));
    let bound_joints =
        bound_joints(hologram.model.lod_parts.iter().flatten().flat_map(|p| &p.skin.palette).map(|j| j.node));
    info!("hologram racer: LODs {:?} at {:?}", hologram.model.lods, hologram.model.lod_thresholds);
    Ok(LoadedBot {
        name: "ghost",
        rig: hologram.info.ghost.clone(),
        anim,
        lods: Vec::new(),
        thresholds: hologram.model.lod_thresholds.clone(),
        model_box,
        bound_joints,
        lamps: Vec::new(),
        gear_flags,
        axes: hologram.info.axes.clone(),
        racer_type: HOLOGRAM_RACER_TYPE,
        hologram: Some(hologram),
        tint,
        board: None,
    })
}

/// The rig nodes of every LOD's palettes, sorted and once each: the joints a racer's bounds read (the render state's
/// mesh list holds all LODs' meshes, 0x829CA390).
fn bound_joints(nodes: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut joints: Vec<usize> = nodes.into_iter().collect();
    joints.sort_unstable();
    joints.dedup();
    joints
}

/// One racer's model, rig, animation, LODs and lamps (`Racers_Activate` 0x82501438: the character's own game object):
/// a bot's or a live racer's (`live`), on any thread; with the look the riders' decision took for its character (a
/// package's: drawn in place of the game object's LOD models, on the look's rig; `content.md` §17.3) — the disc rider
/// `name`'s own, or `added`'s, a rider that stands in for `name` (a server's rider of a session's live racer,
/// `modding.md` §5.4).
pub(super) fn load_racer_as(
    src: &RacerSources,
    name: &'static str,
    gear_flags: u16,
    racer_type: u32,
    look: &LookChoice,
    added: Option<&ContentId>,
) -> Result<LoadedBot> {
    let RacerSources { root, track, db, floats } = *src;
    // `Racers_Activate` 0x82501438: the character's own game object, two LOD models (`bots.md` §10)
    let model = load_bot_model(root, track, name)?;
    for p in &model.problems {
        info!("bot {name} model: {p}");
    }
    // the board its game object reaches, with design 0 (`FUN_82500DA8` 0x82500F24: the racers' loadout sets its `ID`)
    let board = match &model.board {
        Some(b) => match crate::rider::visual::board_part(root, &b.geom, &b.material) {
            Ok(board) => {
                info!("bot {name}: board {} ({})", b.mesh_name, board.source);
                Some(board.into_part())
            }
            Err(e) => {
                warn!("bot {name}: its board {} is not drawn (the level's is): {e:#}", b.mesh_name);
                None
            }
        },
        None => {
            info!("bot {name}: its game object reaches no board (the level's is drawn)");
            None
        }
    };
    let content = ssx_assets::content::GameContent::of(root);
    let package = match look {
        LookChoice::Disc => None,
        LookChoice::Package(at) => {
            let id = match added {
                Some(id) => id.clone(),
                None => ContentId::new(ssx_content::BASE_NAMESPACE, Kind::Character, name)?,
            };
            match ssx_assets::content::characters::bots::bot_look(root, &id, at, model.lods.len()) {
                Ok(l) => {
                    for n in &l.notes {
                        info!("bot {name} look: {n}");
                    }
                    info!("bot {name}: {id}'s look from {} ({})", at.source, at.layer);
                    Some(l)
                }
                Err(e) => {
                    warn!("bot {name}: the package's look is not drawn (the game object's is): {e:#}");
                    None
                }
            }
        }
    };
    let (rig_graph, rig_bind) = package.as_ref().map_or((&model.rig, &model.bind), |l| (&l.rig, &l.bind));
    let rig = GhostRig::from_rig(root, rig_graph, rig_bind)?;
    let (anim, problems) = GhostAnimation::bot(root, db, &rig, floats, name)?;
    for p in problems {
        info!("bot {name} animation: {p}");
    }
    let riders = ssx_assets::content::resolve::MaterialUse::Riders;
    let skin_of = |s: &ssx_assets::character::Skin| -> (Vec<usize>, Vec<Mat4>) {
        (
            s.palette.iter().map(|j| j.node).collect(),
            s.palette.iter().map(|j| Mat4::from_cols_array_2d(&j.inverse_bind)).collect(),
        )
    };
    let racer_lods: Vec<Vec<RacerPart>> = match package {
        None => model
            .lods
            .into_iter()
            .map(|parts| {
                parts
                    .into_iter()
                    .map(|p| {
                        let (palette, inverse_binds) = skin_of(&p.skin);
                        RacerPart {
                            material: content.material_for(&p.material, riders),
                            label: p.mesh_name,
                            mesh: p.mesh,
                            joints: p.skin.joints,
                            weights: p.skin.weights,
                            palette,
                            inverse_binds,
                        }
                    })
                    .collect()
            })
            .collect(),
        Some(l) => l
            .lods
            .into_iter()
            .map(|parts| {
                parts
                    .into_iter()
                    .map(|p| {
                        let (palette, inverse_binds) = skin_of(&p.skin);
                        RacerPart {
                            material: match &p.material {
                                ssx_assets::character::PartMaterial::Disc(m) => content.material_for(m, riders),
                                ssx_assets::character::PartMaterial::Def(d) => (**d).clone(),
                            },
                            label: p.mesh_name,
                            mesh: p.mesh,
                            joints: p.skin.joints,
                            weights: p.skin.weights,
                            palette,
                            inverse_binds,
                        }
                    })
                    .collect()
            })
            .collect(),
    };
    let model_box =
        ssx_bevy_render::objects::model_box(racer_lods.first().into_iter().flatten().filter_map(|p| p.mesh.bounds));
    let bound_joints = bound_joints(racer_lods.iter().flatten().flat_map(|p| p.palette.iter().copied()));
    let mut lods = Vec::new();
    for parts in racer_lods {
        let mut loaded = Vec::new();
        for p in parts {
            let label = p.label;
            match part_from_mesh(root, p.mesh, &label, &p.material).and_then(|part| part.with_skin(p.joints, p.weights))
            {
                Ok(part) => loaded.push(BotPart { label, part, palette: p.palette, inverse_binds: p.inverse_binds }),
                Err(e) => warn!("bot {name} part {label}: {e:#}"),
            }
        }
        lods.push(loaded);
    }
    let (thresholds, game_object) = (model.lod_thresholds, model.game_object);
    // the head lamp: `BotHeadlampOn`'s `LightTrack("character_headlamp_group")` (`bots.md` §10)
    let lamps: Vec<Vec<BotLamp>> = model
        .light_nodes
        .iter()
        .map(|nodes| {
            nodes
                .iter()
                .filter(|n| n.group_name == "character_headlamp_group")
                .filter_map(|n| {
                    let joint = rig.rig.find(&n.joint_name)?;
                    let [x, y, z, w] = n.orientation;
                    Some(BotLamp {
                        joint,
                        local: JointRecord {
                            s: Vec3::new(n.scale[0], n.scale[1], n.scale[2]),
                            q: Quat::from_xyzw(x, y, z, w),
                            p: Vec3::new(n.position[0], n.position[1], n.position[2]),
                        },
                        light: n.light.clone()?,
                    })
                })
                .collect()
        })
        .collect();
    info!(
        "bot {name}: game object {game_object:08x}, LODs {:?} at {thresholds:?}",
        lods.iter().map(|l| l.iter().map(|p| p.label.as_str()).collect::<Vec<_>>()).collect::<Vec<_>>()
    );
    let axes = [("LeftAxeAux", "LeftIceAxe"), ("RightAxeAux", "RightIceAxe")]
        .iter()
        .filter_map(|&(s, t)| {
            let (s, t) = (rig.rig.find(s)?, rig.rig.find(t)?);
            Some((s, t, rig.rig.nodes[t].parent?))
        })
        .collect();
    Ok(LoadedBot {
        name,
        rig,
        anim,
        lods,
        thresholds,
        model_box,
        bound_joints,
        lamps,
        gear_flags,
        axes,
        racer_type,
        hologram: None,
        tint: ssx_physics::session::bots::BOT_TINT,
        board,
    })
}

fn record_transform(r: &JointRecord) -> Transform {
    Transform { translation: r.p, rotation: r.q, scale: r.s }
}

/// What spawning a racer's entities takes: the commands, the asset stores, the level's lights.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct RacerSpawner<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    objects: ResMut<'w, Assets<ObjectMaterial>>,
    foreground: ResMut<'w, Assets<ForegroundMaterial>>,
    characters: ResMut<'w, Assets<CharacterMaterial>>,
    ghosts: ResMut<'w, Assets<GhostMaterial>>,
    /// The holograms' shader hooks followed as the content changes (`render::hooks::follow`).
    ghost_hooks: ResMut<'w, ssx_bevy_render::hooks::follow::FollowedHooks<GhostMaterial>>,
    bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    light: Res<'w, GameLightAssets>,
    /// The game's post chain runs: the holograms draw into its tone-mapped 8-bit frame.
    post: Option<Res<'w, ssx_bevy_render::post::PostSettings>>,
}

impl RacerSpawner<'_, '_> {
    /// The board's mesh and material, made once per level and shared by the racers (each racer gets a copy of the
    /// material that binds its own frame buffer).
    fn board(&mut self, part: LoadedPart) -> (Handle<Mesh>, Handle<CharacterMaterial>) {
        part.add_character(&mut self.meshes, &mut self.images, &self.light, &mut self.characters)
    }

    /// A racer's entities (hidden until its first update): the rig's nodes, a hidden entity per LOD with its parts,
    /// the board; and a warm-up draw of each part and the board (`render::warm_up`): a racer first comes into view
    /// mid-ride (the race's start, a LOD of its own as it nears), so its pipelines are made with the level's.
    pub(super) fn spawn_racer(
        &mut self,
        board_mesh: Option<&(Handle<Mesh>, Handle<CharacterMaterial>)>,
        mut b: LoadedBot,
    ) -> BotVisual {
        let own_board = b.board.take().map(|p| self.board(p));
        let commands = &mut self.commands;
        let root =
            commands.spawn((Name::new(format!("bot {}", b.name)), Transform::default(), Visibility::Hidden)).id();
        let rig_root = commands.spawn((Name::new("bot rig"), Transform::default(), ChildOf(root))).id();
        let bind = world_records(&b.rig.rig, &b.rig.bind, Vec3::ZERO);
        let nodes: Vec<Entity> = b
            .rig
            .rig
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let r = bind.get(i).copied().unwrap_or(JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: Vec3::ZERO });
                commands.spawn((Name::new(n.name.clone()), record_transform(&r), ChildOf(rig_root))).id()
            })
            .collect();
        let mut lods = Vec::new();
        // a character racer's materials bind its frame buffer; a hologram's its own
        let frame = b.hologram.is_none().then(|| RacerFrame::new(&mut self.buffers));
        let mut ghost = None;
        // a hologram: each LOD's parts with one `ghost_character_mat` of the racer's tint
        if let Some(h) = &b.hologram {
            let ldr = self.post.is_some();
            let normal = h.normal_handle(&mut self.images);
            let g = GhostFrame::new(Vec4::from_array(ssx_assets::ghosts::tint_rgba(b.tint)), &mut self.buffers);
            let material = self.ghosts.add(h.material(normal, g.handle(), ldr));
            self.ghost_hooks.add(&format!("hologram racer {}", b.name), &h.hook, vec![material.id()]);
            ghost = Some(g);
            for (k, parts) in h.model.lod_parts.iter().enumerate() {
                let lod = commands
                    .spawn((
                        Name::new(format!("bot {} LOD {k}", b.name)),
                        Transform::default(),
                        Visibility::Hidden,
                        ChildOf(root),
                    ))
                    .id();
                lods.push(lod);
                for (mesh, inverse_bindposes, palette, label) in
                    crate::rider::ghosts::spawn_parts(parts, &mut self.meshes, &mut self.bindposes)
                {
                    let joints: Vec<Entity> = palette.iter().map(|&n| nodes[n]).collect();
                    let warm = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), bevy::light::NotShadowCaster);
                    warm_up::spawn_skinned(commands, warm, inverse_bindposes.clone(), joints.len());
                    commands.spawn((
                        Name::new(format!("bot {} {label}", b.name)),
                        Mesh3d(mesh),
                        MeshMaterial3d(material.clone()),
                        SkinnedMesh { inverse_bindposes, joints },
                        DynamicSkinnedMeshBounds,
                        bevy::light::NotShadowCaster,
                        Transform::default(),
                        ChildOf(lod),
                    ));
                }
            }
        }
        for (k, parts) in b.lods.into_iter().enumerate() {
            let lod = commands
                .spawn((
                    Name::new(format!("bot {} LOD {k}", b.name)),
                    Transform::default(),
                    Visibility::Hidden,
                    ChildOf(root),
                ))
                .id();
            lods.push(lod);
            for p in parts {
                let inverse_bindposes = self.bindposes.add(SkinnedMeshInverseBindposes::from(p.inverse_binds));
                let joints: Vec<Entity> = p.palette.iter().map(|&n| nodes[n]).collect();
                let warm_skin = (inverse_bindposes.clone(), joints.len());
                let bundle = (
                    Name::new(format!("bot {} {}", b.name, p.label)),
                    SkinnedMesh { inverse_bindposes, joints },
                    DynamicSkinnedMeshBounds,
                    Transform::default(),
                    ChildOf(lod),
                );
                if p.part.is_character() {
                    let (mesh, material) =
                        p.part.add_character(&mut self.meshes, &mut self.images, &self.light, &mut self.characters);
                    if let Some(f) = &frame
                        && let Some(mut m) = self.characters.get_mut(&material)
                    {
                        f.bind(&mut m);
                    }
                    let warm = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()));
                    warm_up::spawn_skinned(commands, warm, warm_skin.0, warm_skin.1);
                    commands.spawn((bundle, Mesh3d(mesh), MeshMaterial3d(material)));
                    continue;
                }
                let (mesh, material) = p.part.add(
                    &mut self.meshes,
                    &mut self.images,
                    &self.light,
                    &mut self.objects,
                    &mut self.foreground,
                );
                let (skin, n) = warm_skin;
                match &material {
                    MaterialHandle::Object(m) => {
                        warm_up::spawn_skinned(commands, (Mesh3d(mesh.clone()), MeshMaterial3d(m.clone())), skin, n)
                    }
                    MaterialHandle::Foreground(m) => {
                        warm_up::spawn_skinned(commands, (Mesh3d(mesh.clone()), MeshMaterial3d(m.clone())), skin, n)
                    }
                };
                let mut e = commands.spawn((bundle, Mesh3d(mesh)));
                match material {
                    MaterialHandle::Object(m) => e.insert(MeshMaterial3d(m)),
                    MaterialHandle::Foreground(m) => e.insert(MeshMaterial3d(m)),
                };
            }
        }
        let board = own_board.as_ref().or(board_mesh).filter(|_| b.hologram.is_none()).map(|(mesh, material)| {
            // each racer's own board material, which binds its frame buffer
            let material = self.characters.get(material).cloned().map_or_else(
                || material.clone(),
                |mut m| {
                    if let Some(f) = &frame {
                        f.bind(&mut m);
                    }
                    self.characters.add(m)
                },
            );
            commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), warm_up::draw()));
            commands
                .spawn((
                    Name::new(format!("bot {} snowboard", b.name)),
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material),
                    Transform::default(),
                    ChildOf(root),
                ))
                .id()
        });
        BotVisual {
            name: b.name,
            lods,
            thresholds: b.thresholds,
            model_box: b.model_box,
            bound_joints: b.bound_joints,
            lod: None,
            lamps: b.lamps,
            gear_flags: b.gear_flags,
            lamp_on: false,
            wipeout_clips: Vec::new(),
            rig: b.rig,
            anim: b.anim,
            root,
            nodes,
            board,
            axes: b.axes,
            snapshots: [None, None],
            drawn: Vec::new(),
            trigger_step: None,
            frame,
            ghost,
            racer_type: b.racer_type,
            tint: b.tint,
            fade: HoloFade::default(),
            holo: Vec4::ZERO,
            alpha: 0.0,
            trail: trail::RacerTrail::default(),
        }
    }
}

fn spawn(mut pending: ResMut<PendingBots>, mut spawner: RacerSpawner, paused: Option<Res<crate::ride::PausedFrames>>) {
    // TODO(guess): `dynamicAOMult` stays 1 (the racer's `AoGroundContactTrack` needs interface 0x57EF8508, creator 0x82928AB0); settle: the `ghost_<character>` animatable's QueryInterface (0x82AC0440 / 0x82ACA240).
    let board_mesh = pending.board.take().map(|p| spawner.board(p));
    // the level's board drawn once at the start (`render::warm_up`): a network session's riders draw it, each as they
    // join, with no racer of the level's to have drawn it before
    if let Some((mesh, material)) = &board_mesh {
        spawner.commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), warm_up::draw()));
    }
    let list: Vec<Option<BotVisual>> = std::mem::take(&mut pending.bots)
        .into_iter()
        .map(|b| b.map(|b| spawner.spawn_racer(board_mesh.as_ref(), b)))
        .collect();
    let n = list.len();
    let rng = ssx_assets::career::random::GlobalRandom;
    let floats = std::mem::take(&mut pending.floats);
    let riders = std::mem::take(&mut pending.riders);
    let vault_track = pending.vault_track.take();
    let live = live::LiveVisuals::with_riders(riders);
    spawner.commands.insert_resource(Bots {
        list,
        boards: vec![None; n],
        points: vec![None; n],
        trajectories: vec![None; n],
        snapped: None,
        nis_db: None,
        floats,
        rng,
        // the level's ride from its step 0; the paused frames count over the app's life
        faded: FadeClock { steps: 0, paused: paused.map_or(0, |p| p.0) },
        ribbons: RibbonClock::default(),
        board_mesh,
        streamed: live.sibling(),
        live,
        vault_track,
    });
}

// round pipe2
/// A network session's racers' keys drawn once at the level's start (`render::objects::keys`): the pipelines a live
/// racer's parts ask for made with the level, not when its rider joins mid-ride.
// PORT(choice): a network session's level draws, at its start, one warm-up draw for each pipeline key of the 12 disc
// riders' game objects (LOD parts, boards) and of the looks the riders' decision gives the disc riders and the
// server's riders; the console's racers were loaded with the level.
fn warm_keys(
    mut commands: Commands,
    mut pending: ResMut<PendingBots>,
    mut assets: ssx_bevy_render::objects::keys::KeyAssets,
) {
    let Some(parts) = pending.keys.take() else { return };
    let mut seen = std::collections::HashSet::new();
    let drawn = ssx_bevy_render::objects::keys::spawn(&mut commands, &mut assets, &parts, &mut seen);
    info!("racer keys: {} parts, {} distinct pipeline keys, {} warm-up draws", parts.len(), seen.len(), drawn.draws);
}

fn update(
    time: Res<Time>,
    ride: Option<Res<crate::ride::Ride>>,
    bots: Option<ResMut<Bots>>,
    cameras: Query<(&Camera, &GlobalTransform), ssx_bevy_core::model_view::GameCamera3d>,
    lighting: Option<Res<GameLighting>>,
    mut draw: RacerDraw,
) {
    let (Some(ride), Some(mut bots)) = (ride, bots) else { return };
    let Some(race) = ride.session.bots.as_ref() else { return };
    // the size metric's view (`objects::update_object_lods`)
    let view = cameras.iter().find(|(c, _)| c.is_active).map(|(c, t)| {
        let clip = c.clip_from_view();
        (t.translation(), 1.0 / clip.x_axis.x.abs().max(clip.y_axis.y.abs()))
    });
    // `NightDrop`: the preset's `isNightCondition` > 0 (`keylight.md`)
    let night = lighting.as_ref().is_some_and(|l| l.f("isNightCondition") > 0.0);
    let facts = FrameFacts { view, night, steps: ride.steps };
    // a held ride: dt 0 (0x829E6860); the live racers' clock
    let dt_ticks = if ride.hold { 0.0 } else { (time.delta_secs() * 60.0).min(4.0) };
    // the drawn frame: the pose blocks' interpolation between the last two updates at the render clock (0x829E17A0's
    // frac), as the rider's and the helicopter's
    let lag_ticks = ((ride.steps as f32 / ssx_physics::SIM_HZ - ride.render_time).max(0.0)) * 60.0;
    let frac = 1.0 - (lag_ticks / ssx_physics::DT_TICKS).clamp(0.0, 1.0);
    let Bots { list, trajectories, live, streamed, .. } = &mut *bots;
    let bound = ride.state.start.as_ref().and_then(|l| l.intro.as_ref()).and_then(|i| i.ghost()).is_some();
    let inputs = alpha_inputs(&ride, race);
    for (k, v) in list.iter_mut().enumerate() {
        let Some(v) = v.as_mut() else { continue };
        // `k` the request (`BotRace::requests`), `i` its racer: the own ghost's request without its ghost draws none;
        // only a racer that holds a pool entity is drawn (`Racers_Activate` 0x82501438 hands it one,
        // `Racers_Deactivate` 0x82501990 takes it back once its fade-out is over)
        let Some((i, b)) = race.request_racer(k).filter(|(_, b)| b.entry.is_some()) else {
            draw.hide(v);
            trajectories[k] = None;
            continue;
        };
        // racer kinds 0 and 2: `hologlitchCollisionBlend` as the last fade update left it ([`fade_step`])
        if matches!(v.racer_type, 0 | 2) {
            draw.holo(v);
        }
        // the racer's alpha: its own `BLN_NisActive` while a scene binds it (`Ghost1`, the racer of `entitySet`
        // "ghost" index 0), its `IRaceInterface` +0x28 as the last racers update read it, before that execution's score
        // manager (0x823D1A98 before 0x823D1AD0, `RacerEntry::race_clock_ms`): the race start's execution draws an
        // Explore racer hidden, though its score manager has written the first clock
        v.alpha = v.racer_alpha(b, inputs, i == 0 && bound);
        // `Racer_SetTint` 0x824FD6A0 every update: the tint under the alpha byte (a hologram's `TintColour`)
        draw.tint(v);
        // the frame's pose block, drawn by its snapshot's flag (`Racer_SetTint`'s, the update's alpha above 2⁻²³)
        let Some(shown) = snapshot::drawn(v, frac) else {
            draw.hide(v);
            trajectories[k] = None;
            continue;
        };
        // `BotHeadlampOn`: `NightDrop` ∧ the head lamp item ∧ `RaceStarted`
        let lamp_on = night && v.gear_flags & 1 != 0 && race.running;
        let records = std::mem::take(&mut v.drawn);
        (_, trajectories[k]) = draw.place(&format!("bot {k}"), v, &records, facts, lamp_on, shown);
        v.drawn = records;
    }
    // a network session's live racers after the bots, then a Global Event ride's streamed players
    live.update(race, &ride, live::LiveFrame { facts, dt_ticks, inputs }, &mut draw);
    streamed.update_streamed(race, (live::LiveFrame { facts, dt_ticks, inputs }, frac), &mut draw);
}

/// A racer's `HUD_GhostList` entry before its name: which bot, where its entity stands, its tint's alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacerLabel {
    /// The bot's index in [`ssx_physics::session::bots::BotRace::bots`].
    pub bot: usize,
    /// The drawn racer's `AITrajectory` point: the entity's transform (0x93F14317 vt+0x14) the list projects.
    pub position: Vec3,
    /// `Racers_UpdateFade` 0x82501BA0's alpha ([`BotVisual::alpha`]): the fade for the racer types 0 / 2
    /// ([`HoloFade`]), else 1 (0x82501FAC…0x82501FF0), zeroed as `ssx_physics::session::bots::racer_alpha` says.
    pub alpha: f32,
}

impl Bots {
    /// The racers `HUD_GhostList` 0x8253C7C8 lists: every entity of the group `ghost`, which `Racers_Activate`
    /// 0x82501438 adds each activated racer's entity to whatever its type (0x82501964…0x82501970, `FUN_82D3D858` with
    /// the key of "ghost" `[0x838C9BE0]`) and `Racers_Deactivate` removes it from (0x82501B8C) — a drawn racer not
    /// active (its fading-out time included), under its alpha. The list is written only while the ghost manager's
    /// +0x1E8 holds (the caller's test, `ssx_physics::session::bots::GhostLatches::hud_list`).
    pub fn labels(&self, race: &ssx_physics::session::bots::BotRace) -> Vec<RacerLabel> {
        let mut out = Vec::new();
        for (k, v) in self.list.iter().enumerate() {
            let (Some(v), Some((i, b))) = (v.as_ref(), race.request_racer(k)) else { continue };
            let Some(Some(at)) = self.trajectories.get(k) else { continue };
            if b.entry.is_none() {
                continue;
            }
            out.push(RacerLabel { bot: i, position: at.p, alpha: v.alpha });
        }
        out
    }

    /// Whether the racer `bot` (its index in the race's bots) is drawn now: it holds a pool entity and its last
    /// update's alpha is above 2⁻²³ (`Racers_UpdateFade` 0x82501BA0 → `Racer_SetTint` 0x824FD6A0, [`BotVisual::alpha`]).
    /// Its ribbon (`ribbon_visible`) and its HUD name (`HUD_GhostList` 0x8253C7C8: alpha k · the racer's) show only
    /// with the same alpha, so a racer not drawn shows in no form.
    #[cfg(feature = "scripts")]
    pub fn drawn_racer(&self, race: &ssx_physics::session::bots::BotRace, bot: usize) -> bool {
        self.list.iter().enumerate().any(|(k, v)| {
            v.as_ref().is_some_and(|v| v.alpha > ssx_physics::session::bots::RACER_ALPHA_DRAWN_ABOVE)
                && race.request_racer(k).is_some_and(|(i, b)| i == bot && b.entry.is_some())
        })
    }
}

/// The HUD line (ASCII): per bot its character, clock, lead, progress, finish or gap.
pub fn hud_line(ride: &crate::ride::Ride) -> String {
    let Some(race) = ride.session.bots.as_ref() else { return String::new() };
    let ev = &ride.session.event;
    let split = ev.split_times.last().copied();
    let clock = |ms: u32| format!("{}:{:06.3}", ms / 60_000, (ms % 60_000) as f32 / 1000.0);
    let items: Vec<String> = race
        .bots
        .iter()
        .enumerate()
        .map(|(k, b)| {
            let name = ssx_physics::session::bots::character_name(b.request.character).to_uppercase();
            let r = ev.racers.get(k);
            let state = match (r.and_then(|r| r.finish_ms), b.removed, b.kept.is_some()) {
                (Some(ms), ..) => format!("FINISHED {}", clock(ms)),
                (None, true, _) => "removed".to_string(),
                (None, _, true) => "kept".to_string(),
                (None, false, false) => format!("{:.0}%", 100.0 * r.map_or(0.0, |r| r.progress)),
            };
            let state = match &b.entry {
                Some(e) => format!("{state} fade {:.2}", e.fade),
                None if b.removed => format!("{state}, gone"),
                None => format!("{state}, inactive"),
            };
            // against the race clock the racer reached that split at (`IRaceInterface` +0x2C + 4·split), once it has
            let gap = split
                .zip(r)
                .and_then(|((k, ms), r)| {
                    let at = r.split_ms[usize::try_from(k).ok()?];
                    (r.split >= k).then(|| (ms as f32 - at as f32) / 1000.0)
                })
                .map_or(String::new(), |d| format!(" {d:+.2} s"));
            format!(
                "{name} {state} | clock {:.1} s x{:.2} lead {:+.0} m{gap}{}",
                b.clock.seconds,
                b.factor,
                b.lead,
                if b.contacts > 0 { format!(" | {} contacts", b.contacts) } else { String::new() }
            )
        })
        .collect();
    let when = if race.running { "racing" } else { "waiting for the start" };
    let split = split.map_or(String::new(), |(k, _)| format!(", gaps at split #{}, + = behind", k + 1));
    // the ghost manager's +0x1E8 and the racers manager's +0xB8 (`GhostLatches`, `racer_alpha`)
    let on = |b: bool| if b { "on" } else { "off" };
    let latches = format!(", list {}, gate {}", on(ride.session.ghost_manager.hud_list), on(race.ready_gate));
    format!("\nBOTS ({when}{latches}{split}):\n  {}\n", items.join("\n  "))
}

#[cfg(test)]
mod tests;
