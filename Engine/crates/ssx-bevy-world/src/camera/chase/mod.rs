//! The ride's chase camera: the game's camera state flows and graphs (`SF_Cam3P_Normal`, 15P, far, reverse, the
//! skydive's `SF_Cam3P_Tutorial`) under the meta graphs `CameraControllerMeta3P_Normal` / `15P` / `_Tutorial` /
//! `CameraControllerMeta`, run once per ride step and drawn as the view render state's blend
//! (`Docs/research/animation.md` §2.1.2, §5.1; `camera.md`); the rewind's part (`riding-logic.md` §12.5), the noise
//! layers, the start after a NIS and the camera type (the Back button's, the objectives' writes). Tab: fly.

use bevy::prelude::*;

use crate::camera::graph::{
    self as graph, CamTag, CameraNodeTags, CameraPresets, Channels, Flow, Inputs, Lowpass, Shared, TutorialInputs,
};
use ssx_bevy_core::camera::{GAME_NEAR, GAME_REST_HFOV_DEG};
// the camera types (`INT_CameraType_*`), the shell's and the audio's too
use crate::ride::Ride;
use crate::rider::anim::player_speed;
use crate::rider::skin::RiderRig;
pub(crate) use ssx_bevy_core::world_bridge::{
    CAMERA_TYPE_15P, CAMERA_TYPE_FAR, CAMERA_TYPE_NORMAL, CAMERA_TYPE_REVERSE, CAMERA_TYPE_TUTORIAL,
};
use ssx_physics::session::camera::TutorialValues;

mod collision;
mod entry;
mod follow;
mod meta;
mod nis;
mod noise;
pub mod replay;
mod spectate;
mod update;

pub(super) use collision::QUERY_CLASS_MASK;
use collision::{Queries, TICKS_SINCE_COLLISION};
use follow::step;
pub use follow::{follow, fov_near, set_projection, toggle};
use meta::TutorialMetaFilters;
use nis::{ActorState, NisStart};
use noise::CarvingNoise;
pub use noise::{CameraNoise, load_noise};
pub use spectate::{Followed, SpectateTarget, spectate_inputs, upright};

/// The camera graphs' presets for a ride (any thread): `anim_all.cba` with the packages' records applied, each checked
/// against its bound and the cross checks (`ssx_assets::content::data::camera`); a refused value keeps the disc's.
/// The refusals and the values a package changed are logged.
pub fn load_presets(big_root: &std::path::Path) -> anyhow::Result<CameraPresets> {
    let (presets, problems) = CameraPresets::load(big_root)?;
    for problem in &problems {
        warn!("chase camera: a preset refused, the disc's value kept: {problem}");
    }
    let changed = presets.differences();
    if !changed.is_empty() {
        info!("chase camera: the presets a package changed: {}", changed.join(", "));
    }
    Ok(presets)
}

/// The port's quality-of-life switches the camera reads each step ([`Inputs::qol`]): the game's host hands it the
/// front end's every frame; the asset viewer has none (all off: the original camera).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CameraQol(pub ssx_config::port_options::Qol);

/// Registers the per-step camera update ([`step`], while a ride runs) and its state.
pub fn register(app: &mut App) {
    app.init_resource::<ChaseCamera>()
        .init_resource::<CameraQol>()
        .add_systems(FixedPostUpdate, step.run_if(resource_exists::<crate::ride::Ride>));
    ssx_bevy_core::level_scope::scoped::<SpectateTarget>(app);
    ssx_bevy_core::level_scope::scoped::<CameraNoise>(app);
}

pub fn reset_level(world: &mut World) {
    world.insert_resource(ChaseCamera::default());
}

/// The main view as the view render state carries it (`ViewRenderObjState`): eye, orientation, horizontal FOV, near
/// clipping plane.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Snapshot {
    position: Vec3,
    rotation: Quat,
    fov_deg: f32,
    near: f32,
}

/// `MaxTicksInIntroCam` 5 (the camera types: `ssx_bevy_core::world_bridge`).
const MAX_TICKS_IN_INTRO_CAM: f32 = 5.0;

/// `FLT_CameraTypeTransitionSpeedSet`'s asset default (the graphs write it; its preset is the `…Default` asset's).
const TYPE_TRANSITION_SPEED_SET: f32 = 0.015;

/// The meta graphs' game state besides [`Shared`] (asset defaults).
#[derive(Clone, Copy, Debug)]
struct MetaState {
    filtered_speed: f32,
    filtered_desired_speed: f32,
    transition_speed_current: f32,
    target_offset: Vec3,
    target_desired: Vec3,
    position_offset: Vec3,
    position_desired: Vec3,
    ideal_distance: f32,
    ticks_in_intro_cam: f32,
    camera_type: i32,
    /// `GSENUM_CameraType`: `INT_CameraType` as `CameraUpdateSceneOp` copied it (FUN_82D01400, op 11), the type
    /// `SF_Camera`'s transitions read (their `EnumTrueConditions` / `EnumFalseConditions`, `GSENUM_CameraType@N`).
    /// `list_rewind_gamestate_exclusion` does not hold it: the rewind's restore brings the snapshot's back.
    gs_camera_type: i32,
    camera_type_last: i32,
    fallback_type: i32,
    type_speed_set: f32,
    meta_speed: f32,
    meta_desired_speed: f32,
    type_transition_speed: f32,
    meta_target_offset: Vec3,
    meta_target_desired: Vec3,
    meta_position_offset: Vec3,
    meta_position_desired: Vec3,
    ticks_to_force_avoidance: f32,
    /// `BLN_CameraTypeTransitionSnapImmediately`, `INT_CameraTypeCycleIndex`: the Back button's cycle.
    snap: bool,
    cycle_index: i32,
    /// `BLN_CameraTriggerBlendReset`: written by the start camera alone (`CameraControllerStart` `[27]`).
    trigger_blend_reset: bool,
}

impl MetaState {
    /// The asset defaults with the drop's camera type `ty` ([`initial_type`]).
    fn typed(ty: i32) -> Self {
        Self { camera_type: ty, gs_camera_type: ty, camera_type_last: ty, fallback_type: ty, ..Self::default() }
    }

    /// The camera types of `of` (the type, the last, the fallback and the Back button's place in its cycle) alone, the
    /// rest at the asset defaults.
    fn types(of: &Self) -> Self {
        Self {
            camera_type: of.camera_type,
            gs_camera_type: of.camera_type,
            camera_type_last: of.camera_type_last,
            fallback_type: of.fallback_type,
            cycle_index: of.cycle_index,
            ..Self::default()
        }
    }
}

impl Default for MetaState {
    fn default() -> Self {
        Self {
            filtered_speed: 0.0,
            filtered_desired_speed: 0.0,
            transition_speed_current: 1.0,
            target_offset: Vec3::ZERO,
            target_desired: Vec3::ZERO,
            position_offset: Vec3::ZERO,
            position_desired: Vec3::ZERO,
            ideal_distance: 4.0,
            ticks_in_intro_cam: 0.0,
            camera_type: 0,
            gs_camera_type: 0,
            camera_type_last: 0,
            fallback_type: 0,
            type_speed_set: TYPE_TRANSITION_SPEED_SET,
            meta_speed: 0.0,
            meta_desired_speed: 0.0,
            type_transition_speed: 1.0,
            meta_target_offset: Vec3::ZERO,
            meta_target_desired: Vec3::ZERO,
            meta_position_offset: Vec3::ZERO,
            meta_position_desired: Vec3::ZERO,
            ticks_to_force_avoidance: 0.0,
            snap: false,
            cycle_index: -1,
            trigger_blend_reset: false,
        }
    }
}

/// The stateful filters of one meta graph instance: the roll and FOV low-pass filters.
#[derive(Clone, Copy, Debug, Default)]
struct MetaFilters {
    roll: Lowpass<f32>,
    fov: Lowpass<f32>,
    /// `CameraControllerMeta15P`'s position filters: the target velocity (`[7]`) and the pivot's offset (`[19]`).
    velocity: Lowpass<Vec3>,
    pivot: Lowpass<Vec3>,
}

/// The controller instance of an `SF_Camera` node (its +0x38, built with the node by 0x82B78618): the type's meta
/// graph with its filters, its layers' clocks and the state flow under it, fresh with each entry. The start node's
/// state is the camera's game state ([`StartState`]): its instance holds nothing.
#[derive(Clone, Debug)]
struct NodeGraph {
    node: CamNode,
    flow: Flow,
    /// `CameraControllerMeta3P_Normal`'s / `_Far`'s / `_Reverse`'s filters, `CameraControllerMeta15P`'s and
    /// `CameraControllerMeta3P_Tutorial`'s.
    meta3p: MetaFilters,
    meta15: MetaFilters,
    meta_tutorial: TutorialMetaFilters,
    /// The shake layer's clock (clip ticks; `UpdateMode` 3: at its start while the layer is off).
    shake_time: f32,
    /// The noise layers: the carving array and the wipeout layer's clock (clip ticks).
    carving: CarvingNoise,
    wipeout_time: f32,
}

impl NodeGraph {
    /// The node's construction: the flow at its start node, the filters and layers fresh, the carving array at the
    /// signal `carving_signal`.
    fn entered(node: CamNode, carving_signal: f32) -> Self {
        let flow = match node {
            CamNode::Reverse => Flow::reverse(),
            CamNode::P15 => Flow::cam15p(),
            CamNode::Far => Flow::far(),
            CamNode::Tutorial => Flow::tutorial(),
            CamNode::Start | CamNode::Normal => Flow::default(),
        };
        Self {
            node,
            flow,
            meta3p: MetaFilters::default(),
            meta15: MetaFilters::default(),
            meta_tutorial: TutorialMetaFilters::default(),
            shake_time: 0.0,
            carving: CarvingNoise::new(carving_signal),
            wipeout_time: 0.0,
        }
    }
}

impl Default for NodeGraph {
    /// The start node's instance, which holds nothing.
    fn default() -> Self {
        Self::entered(CamNode::Start, 0.0)
    }
}

/// The default BlendCurve of a transition without one (0x82B6F198 → 0x82DDB348: f2 = 8 ticks at [0x8202E794],
/// curve 0): `conduit_cam_select`'s into the normal, 15P and tutorial nodes, and every type node's into the conduit
/// (whose blend no take builds: [`TakeOld::Left`]).
const DEFAULT_TAKE_TICKS: f32 = 8.0;

/// The BlendCurve of `conduit_cam_select`'s transition into `node` (`anim_all.cba`): the far node's `OverrideBlend`
/// of 6 ticks, the reverse node's of 0 (a cut: dropped before its old side runs), the default for the rest.
fn take_blend_curve(node: CamNode) -> (f32, i64) {
    match node {
        CamNode::Far => (6.0, 0),
        CamNode::Reverse => (0.0, 0),
        CamNode::Start | CamNode::Normal | CamNode::P15 | CamNode::Tutorial => (DEFAULT_TAKE_TICKS, 0),
    }
}

/// A camera pose as `Pose_Blend` (0x82DA2390 → 0x8318A978) mixes it at a take: channels 0, 1, 2, 4 and the
/// `CameraEye` joint the layers write.
#[derive(Clone, Copy, Debug)]
struct TakePose {
    channels: Channels,
    eye: (Quat, Vec3),
}

impl TakePose {
    /// `self` (the new side) with `old` at the old side's weight `w`.
    fn blend(&self, old: &TakePose, w: f32) -> TakePose {
        TakePose {
            channels: graph::blend(&self.channels, &old.channels, w),
            eye: noise::blend_eye(self.eye, old.eye, w),
        }
    }
}

/// The blend of an `SF_Camera` take (`camera.md` §5): the entered node's +0x288, the BlendCurve of the take's last
/// transition, the one out of `conduit_cam_select` (0x82B6F198; the default 8 ticks, curve 0; far 6; reverse 0), whose
/// old side is the camera node left: a take makes one node for all its links (0x82B792B0: one constructor call,
/// 0x82B7965C), the conduit is none. `SF_Camera`'s `MaxActiveNodes` 1 freezes that side at the take (0x82B671B0 →
/// `FrozenController_Create` 0x82B64778 over the blend it was still in, else its graph): its first update runs that at
/// dt 0 and stores the pose (0x82B64848 → 0x82DD6158), every later one loads the stored pose (0x82DD2F88).
#[derive(Clone, Debug)]
struct TakeBlend {
    /// The BlendCurve's elapsed ticks, its duration (ticks) and its curve.
    elapsed: f32,
    ticks: f32,
    curve: i64,
    old: TakeOld,
}

/// The take blend's old side.
#[derive(Clone, Debug)]
enum TakeOld {
    /// Before its first update: the node left, frozen at the take with the blend it was still in (`blend`) and run
    /// once more at dt 0 (`graph`). `ticks` and `curve` are the BlendCurve of its transition into the conduit, which
    /// the game does not build: read at 0 elapsed alone, where a type node's (8 ticks) weighs the node left 1.
    Left { graph: Box<NodeGraph>, blend: Option<Box<TakeBlend>>, ticks: f32, curve: i64 },
    /// The stored pose.
    Frozen(TakePose),
}

impl TakeBlend {
    /// A BlendCurve's old weight in an update of `dt` ticks run directly (0x82DE33D0): `curve(e / T)` after
    /// `e += dt` (`t` = 1 for a duration ≤ 0).
    fn weight_after(elapsed: f32, ticks: f32, curve: i64) -> f32 {
        let t = if ticks <= 0.0 { 1.0 } else { elapsed / ticks };
        ssx_assets::anim_eval::curve_weight(t, curve)
    }
}

/// `SF_Camera`'s active node: the start camera or a camera type's meta graph (`conduit_cam_select`); the near, side
/// and vista cameras are not ported (`camera.md` §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CamNode {
    /// `state_camera_start` (`CameraControllerStart`).
    Start,
    Normal,
    Reverse,
    P15,
    Far,
    /// `state_camera_3p_tutorial` (`CameraControllerMeta3P_Tutorial` over `SF_Cam3P_Tutorial`; `camera.md` §16).
    Tutorial,
}

/// The start camera's game state and `CameraUpdateSceneOp`'s NIS flags (0x82D01048, 0x82D01140 → 0x82D01728).
#[derive(Clone, Copy, Debug)]
struct StartState {
    /// `FLT_CameraStartIterations`, `BLN_CameraStartState`, `BLN_CameraStartComplete` (reset while not procedural).
    iterations: f32,
    state: bool,
    complete: bool,
    /// `BLN_CameraWasInNIS`: the NIS's active signal one execution late (`camera.md` §1).
    was_in_nis: bool,
    in_nis: bool,
    nis_active: bool,
    in_procedural: bool,
}

impl StartState {
    fn defaults() -> (f32, bool, bool) {
        (-1.0, true, false)
    }
}

/// The NIS camera rig's last pose and `QUAT_NisOrientation` / `VEC_TargetStartPosition`: the hinge reset point.
#[derive(Clone, Copy, Debug)]
struct NisRig {
    trajectory: (Quat, Vec3),
    eye: (Quat, Vec3),
    fov_deg: f32,
    /// `Interest.t` (channel 2) and `NearClipDistance` (channel 7, `None`: the clip writes none) as the clip leaves
    /// them, before `CameraPostUpdatePhysicsQueries`: what the entry blend reads of the NIS side ([`entry`]).
    interest: Vec3,
    near: Option<f32>,
    nis_orientation: Quat,
    start_position: Vec3,
}

/// A camera type's wipeout noise layer: none (15P), `UpdateMode` 3 (normal) or 1 (far).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wipeout {
    None,
    OnWeight,
    Always,
}

/// The noise layers' signals: (layer weight, the subject's signal) of the carving and the wipeout layer.
#[derive(Clone, Copy, Debug)]
struct NoiseSignals {
    carving: (f32, f32),
    wipeout: (f32, f32),
}

/// The camera's part of a rewind snapshot (0x82C7A308: its game state and its pose block, 0x82C75EF8).
#[derive(Clone, Copy, Debug)]
struct CamSnapshot {
    shared: Shared,
    meta: MetaState,
    queries: Queries,
    ticks_since_collision: f32,
    previous: Option<Vec3>,
    camera_pos: Option<Vec3>,
    target: Option<Vec3>,
    pose: Channels,
    /// `CameraEye.q` / `.t` (0x82C74D88).
    eye: (Quat, Vec3),
    start: StartState,
    /// Channel 7 after `CameraPostUpdatePhysicsQueries` (the channels `rewind_camera` restores).
    near: f32,
    /// The port's count of Back presses when the snapshot was recorded ([`Chase::picks`]; not the console's).
    picks: u32,
}

impl CamSnapshot {
    /// The pose block's blend towards `nb`'s at `alpha` (`RewindPlaybackSceneOp`'s camera branch 0x82C65D28…0x82C65D60
    /// → 0x82C793E0 → 0x82C77FE0, `cur + (nb − cur)·alpha`). The block (`RewindEntity_RecordCameraBlock` 0x82C75EF8,
    /// the channel table's DOF names at 0x8383913C) holds `Trajectory` q / t (+0x00 / +0x10), `Interest.t` (+0x20),
    /// `CameraEye.t` (+0x30), `CameraEye.q` (+0x40) and `Interest.Roll`, `Lens.FieldOfView`, `Lens.FocusDistance`
    /// (+0x50…+0x58); the orientations take `nb`'s on the short arc (dot > 0, else its negation) and are normalised,
    /// the rest is lerped. The port's rig has no roll or focus distance; the near plane is not in the block.
    fn blend_pose(&self, nb: &CamSnapshot, alpha: f32) -> (Channels, (Quat, Vec3)) {
        let rig = crate::camera::graph::blend(&self.pose, &nb.pose, alpha);
        let (q, t) = self.eye;
        let to = if q.dot(nb.eye.0) > 0.0 { nb.eye.0 } else { -nb.eye.0 };
        let eye = (Quat::from_vec4(Vec4::from(q).lerp(Vec4::from(to), alpha)).normalize(), t.lerp(nb.eye.1, alpha));
        (rig, eye)
    }
}

/// The chase camera's debug logs, read from the environment once per camera (`SSX_CAMERA_LOG`, `SSX_CAMERA_NOISE_LOG`,
/// `SSX_AVALANCHE_LOG` = `on`), not on every update.
#[derive(Clone, Copy, Debug, Default)]
struct Logs {
    update: bool,
    noise: bool,
    avalanche: bool,
}

impl Logs {
    fn from_env() -> Self {
        let on = |key| ssx_bevy_render::post::env_is(key, "on");
        Self { update: on("SSX_CAMERA_LOG"), noise: on("SSX_CAMERA_NOISE_LOG"), avalanche: on("SSX_AVALANCHE_LOG") }
    }
}

/// What one camera execution reads of the ride besides [`Inputs`]: the collision world (the queries, the near plane),
/// the step count, the execution just run and the rewind playback's slots and blend (`(cur, nb, alpha)`, the ones the
/// rider is drawn at).
#[derive(Clone, Copy)]
struct StepContext<'a> {
    collision: &'a ssx_physics::collision::CollisionWorld,
    steps: u64,
    exec: Option<ssx_physics::session::Execution>,
    playback: Option<(usize, usize, f32)>,
}

impl<'a> StepContext<'a> {
    fn of(ride: &'a Ride) -> Self {
        Self {
            collision: &ride.world().collision,
            steps: ride.steps,
            exec: ride.last_exec,
            playback: ride.session.buffer.playback_slots(),
        }
    }
}

/// The camera's state between steps and its last two snapshots.
pub struct Chase {
    /// The run of the level the camera's actor belongs to ([`Ride::run`]): a restart makes a new one.
    run: u32,
    shared: Shared,
    meta: MetaState,
    /// `SF_Camera`'s active node and its controller instance.
    graph: NodeGraph,
    /// The blend of the last `SF_Camera` take while it runs ([`TakeBlend`]).
    take: Option<TakeBlend>,
    metac: MetaFilters,
    /// The active `SF_Camera` node's tag collection and the sets of the nodes it left ([`CamNode::tags`]).
    node_tags: CameraNodeTags,
    /// The camera entity's pose (channels 0, 1, 2, 4) as the last update left it.
    rig: Channels,
    /// Channel 7, the near clipping plane, after `CameraPostUpdatePhysicsQueries` ([`collision::post_update_near`]).
    near: f32,
    ticks_since_collision: f32,
    /// `VEC_CameraPosFromGame` and `VEC_CameraPos` (`CameraControllerMeta` `[62]`).
    previous: Option<Vec3>,
    camera_pos: Option<Vec3>,
    /// `VEC_TargetPosition` as the last execution's `QueryTask_Cam_GetTarget` left it: the camera's interaction
    /// queries run at `SOM_Game` ops 29 / 30, after `CameraPhysicsQueriesSceneOp` (op 25) and before
    /// `CameraControllerUpdate` (op 32), so the collision sweeps start at the rider of the execution before.
    target: Option<Vec3>,
    queries: Queries,
    snapshots: Vec<Option<CamSnapshot>>,
    rewinding: bool,
    steps: u64,
    prev: Snapshot,
    curr: Snapshot,
    /// The camera manager's warp count (+0xE38) the two view snapshots were written with (A, B): the view state's
    /// header byte (`FSGameSimulation_WriteViewState` 0x823CFE78 → +0x90 of each view slot).
    view_warps: (u32, u32),
    start: StartState,
    /// The objectives' `INT_CameraType` writes this camera has taken ([`ssx_physics::session::camera::CameraActor`]).
    camera_type_writes: u64,
    nis_rig: Option<NisRig>,
    /// The camera rig's `CameraEye` joint (local q, t under `Trajectory`), written only by the noise layers.
    eye: (Quat, Vec3),
    /// The snapshots are the intro NIS camera's (`state_gameloop_playnis`: the graphs do not run).
    nis: bool,
    /// `SF_GameLoop`'s blend into the NIS from gameplay, while it runs: the gameplay camera as its old side.
    entry: Option<entry::EntryBlend>,
    /// The camera left `state_gameloop_gameplay` and runs on as that blend's slave ([`Chase::exit`]).
    exited: bool,
    /// A spectator's camera on a remote rider (multiplayer phase 3): the rider it follows ([`SpectateTarget`]).
    spectating: Option<Followed>,
    /// `VEC_FilteredVelocity` of the rider followed ([`Self::follow_filtered`]).
    followed_velocity: Vec3,
    /// The type of the newest Back press not reported yet (`CameraTypeLink::picked`).
    picked: Option<i32>,
    /// The Back presses this camera has taken (wrapping) and the newest one's type: the switch `keep_camera`'s rewind
    /// ([`Chase::restore`]) tells a press after the hand-back snapshot by the count the snapshot holds.
    picks: (u32, i32),
    logs: Logs,
}

/// The chase camera; `None` until the first update and after a reset.
#[derive(Resource, Default)]
pub struct ChaseCamera(Option<Chase>);

impl ChaseCamera {
    /// The view's forward as the last update left it (+X of its rotation; `None` before the first): where the camera on
    /// foot starts looking (`rider.onFoot`).
    pub fn forward(&self) -> Option<Vec3> {
        self.0.as_ref().map(|c| c.curr.rotation * Vec3::X)
    }

    /// `BLN_State_ReverseCamera` and `QUAT_CameraOrientation` (`PlayerUpdateSceneOp_InputAndJumpTimers` 0x82CF5B08):
    /// `Some` while the active node is `state_camera_3p_reverse` and the intro NIS camera does not own the view. The
    /// orientation is the meta graph's LookAt (`QUAT_CameraOrientation`, +X forward, +Y up, +Z right).
    pub fn reverse_camera(&self) -> Option<Quat> {
        let c = self.0.as_ref()?;
        (c.graph.node == CamNode::Reverse && !c.nis).then_some(c.shared.camera_orientation)
    }

    /// The rider's point the photo camera turns about (`VEC_TargetPosition` as the last execution left it): `Some`
    /// while the gameplay camera owns the view — not the intro NIS's, not after the camera left
    /// `state_gameloop_gameplay`, not a spectator's (`shell::game_level::photo`, round modcam1).
    pub fn photo_target(&self) -> Option<Vec3> {
        let c = self.0.as_ref()?;
        c.target.filter(|t| t.is_finite() && !c.nis && !c.exited && c.spectating.is_none())
    }
}

/// The graphs' inputs from the newest step's ride state
/// (`QueryTask_Cam_GetTarget`, `QueryTask_Cam_GetHeli`; 0x82F8E310;
/// `Docs/research/camera.md` §9).
fn inputs(ride: &Ride, rig: Option<&mut RiderRig>, qol: ssx_config::port_options::Qol) -> Inputs {
    let (s, actor) = (&ride.state, &ride.session.camera);
    let (pose, _) = ride.step();
    let target_pos = pose.traj;
    let (target_rot, speed) = match rig {
        Some(r) => {
            let graph = r.anim.graph_mut();
            let rot = graph.trajectory_joint().map_or(pose.traj_rot, |_| graph.trajectory_rotation());
            (rot, r.anim.player_speed())
        }
        None => (pose.traj_rot, player_speed(s, s.in_air())),
    };
    Inputs {
        target_pos,
        target_up: target_rot * Vec3::Y,
        velocity: s.filtered_velocity,
        speed,
        ground_normal: s.ground_normal,
        lean: s.kin.lean_norm,
        // `QueryTask_Cam_GetTarget` 0x82EB4E58 relays the rider's `BLN_State_Airborne ∨ BLN_State_Jump`, the
        // `SF_Ride` nodes' active signals: also on the ground while a jump node left inside the take loop before its
        // first update has raised `BLN_State_Airborne` from its `SF_Jump`, and not in `state_janked_in_air`.
        airborne: s.state_airborne || s.state_jump(),
        wipeout: s.landing.tumbling,
        boosting: s.boost.is_boosting,
        grinding: s.grind.is_grinding(),
        dead: s.death.dead_by_death_plane,
        track_finished: ride.session.flow.track_finished,
        aggregate_mass: s.avalanche.published.aggregate.mass,
        bailed_by_avalanche: s.avalanche.bailed_because_of_avalanche,
        alive: s.death.is_alive(),
        heli_position: s.heli.heli_position,
        heli_interact: ride.heli.as_ref().is_some_and(|h| h.interaction.interact),
        heli_time: ride.heli.as_ref().map_or(0.0, |h| h.interaction.time),
        back_press: ride.back_press,
        tutorial: TutorialInputs {
            values: actor.tutorial.resolved(&TutorialValues::with_presets(&ride.camera_presets)),
            random_offset: actor.random_offset,
            jump_launch_velocity: s.jump.launch,
            auto_upright: s.airborne_auto_upright,
            goofy: s.goofy,
            target_rotation: target_rot,
        },
        presets: camera_presets(ride, qol),
        qol,
    }
}

/// The presets the camera reads this step: the ride's, with `FLT_CameraAvalancheIntensityPreset` as a script last
/// wrote it on `TheCamera` (himeast1001's objectives: 0 within 100 m of the end; `CameraActor::avalanche_intensity`),
/// and the close camera's hinge of the quality-of-life switch ([`close_follow`]).
fn camera_presets(ride: &Ride, qol: ssx_config::port_options::Qol) -> CameraPresets {
    let p = &ride.camera_presets;
    let p = CameraPresets { avalanche_intensity_preset: ride.session.camera.avalanche_intensity(p), ..*p };
    if qol.smooth_close_camera { close_follow(p) } else { p }
}

/// The close camera's hinge distances of the switch `smooth_close_camera`: 8 m on the ground and the rails, 11 m in the
/// air, each only where the presets have the disc's (a value a package changed stays the package's).
// PORT(choice): with the Camera Settings' switch `smooth_close_camera` on (PR #161) the 15P camera's hinge stands 8 m
// behind the pivot (FLT_Camera15PHingeDistancePreset) and 11 m in the air (…AirPreset) where the ride's presets are the
// disc's 4 m and 8 m, about as far back for its distance as the default camera; a package's other value is kept. The
// console's camera reads the presets as anim_all.cba has them.
fn close_follow(mut p: CameraPresets) -> CameraPresets {
    let d = CameraPresets::DISC;
    for (value, disc, ours) in [(&mut p.p15_hinge, d.p15_hinge, 8.0), (&mut p.p15_hinge_air, d.p15_hinge_air, 11.0)] {
        if *value == disc {
            *value = ours;
        }
    }
    p
}

/// The hinge reset offset (`CameraHingeBehavior const Vector3 vecA`) about `QUAT_NisOrientation`.
const WARP_HINGE_OFFSET: Vec3 = Vec3::new(0.0, 2000.0, -100.0);

impl Chase {
    /// An objectives' write of `INT_CameraType` since the camera's last update: the variable the camera graphs read
    /// (and the meta graph's Back cycle writes) takes it (`TheCamera`'s `DO_SetGameStateValue`, at the frame's head).
    fn take_camera_type(&mut self, camera: &ssx_physics::session::camera::CameraActor) {
        take_camera_type(&mut self.meta, &mut self.camera_type_writes, camera);
    }

    /// The race start's write of `INT_CameraFallbackType` (0x82399DA8 on `MsgTriggerRaceStart`; `camera.md` §8).
    fn restore_fallback(&mut self, saved: i32) {
        if self.meta.camera_type != CAMERA_TYPE_REVERSE {
            info!("chase camera: the race start's INT_CameraFallbackType {saved} (the profile's camera type)");
            self.meta.fallback_type = saved;
        }
    }

    /// The camera state every construction shares (asset defaults, the drop's camera type).
    fn base(steps: u64, shared: Shared, meta: MetaState, node: CamNode, rig: Channels, eye: (Quat, Vec3)) -> Self {
        let none =
            Snapshot { position: Vec3::ZERO, rotation: Quat::IDENTITY, fov_deg: GAME_REST_HFOV_DEG, near: GAME_NEAR };
        let graph = NodeGraph::entered(node, shared.carving_weight);
        Self {
            run: 0,
            shared,
            meta,
            graph,
            take: None,
            metac: MetaFilters::default(),
            node_tags: CameraNodeTags::entered(node.tags()),
            rig,
            near: GAME_NEAR,
            ticks_since_collision: TICKS_SINCE_COLLISION,
            previous: None,
            camera_pos: None,
            target: None,
            queries: Queries::default(),
            snapshots: Vec::new(),
            rewinding: false,
            steps,
            prev: none,
            curr: none,
            view_warps: (0, 0),
            start: StartState {
                iterations: -1.0,
                state: true,
                complete: false,
                was_in_nis: false,
                in_nis: false,
                nis_active: false,
                in_procedural: false,
            },
            camera_type_writes: 0,
            nis_rig: None,
            eye,
            nis: false,
            entry: None,
            exited: false,
            spectating: None,
            followed_velocity: Vec3::ZERO,
            picked: None,
            picks: (0, 0),
            logs: Logs::from_env(),
        }
    }

    /// A camera without a NIS before it, its first update on the newest step's state (`camera.md` §9); in the camera
    /// type of the run's camera before it, `kept`, where there is one.
    fn new(ride: &Ride, i: &Inputs, view: Snapshot, clip: Option<&CameraNoise>, kept: Option<&ActorState>) -> Self {
        let dt = if ride.steps == 0 { 0.0 } else { ride.step().1 };
        let mut types = kept.map_or_else(|| MetaState::typed(initial_type(ride)), |k| k.meta);
        let mut writes = kept.map_or(ride.session.camera.camera_type_writes, |k| k.camera_type_writes);
        take_camera_type(&mut types, &mut writes, &ride.session.camera);
        let mut c = Self::without_nis(StepContext::of(ride), ride.state.level_start, &types, i, view, dt, clip);
        (c.run, c.camera_type_writes) = (ride.run(), writes);
        c
    }

    /// [`Chase::new`] on its parts: the level start (the hinge's reset point) and the camera types of `types`.
    fn without_nis(
        ctx: StepContext,
        level_start: Vec3,
        types: &MetaState,
        i: &Inputs,
        view: Snapshot,
        dt: f32,
        clip: Option<&CameraNoise>,
    ) -> Self {
        let hinge = level_start + WARP_HINGE_OFFSET;
        let rig = Channels {
            position: view.position,
            rotation: view.rotation,
            interest: view.position,
            fov_deg: view.fov_deg,
        };
        // Docs/research/camera.md §3, §7
        // TODO(guess): a camera without a NIS before it (viewer-only: every `ui_drop` starts with an intro NIS) starts as one long past its start — the camera's default level start (`toc_snow_start_ready_loop_camera`: a TrajectoryOffsetController by `VEC_LevelStartPosition` / `QUAT_LevelStartOrientation` over the 100-tick clip `snow_start_ready_loop_camera`) is not ported,
        // its `VEC_LevelStartPosition` writer not found (the image's id 0x61 setters are player 0's — 0x82398FF0, 0x824832FC, 0x82482A70 — and the racers', 0x824B72DC; the asset defaults would put the clip at the world origin; a relay in `anim_all.cba` was not checked); settle: the camera's level-start values, then port that clip with [`Chase::after_nis`]'s hand-over.
        let meta = MetaState {
            filtered_speed: 1.0,
            filtered_desired_speed: 1.0,
            meta_speed: 1.0,
            meta_desired_speed: 1.0,
            type_speed_set: 1.0,
            ticks_in_intro_cam: 1000.0,
            trigger_blend_reset: true,
            ..MetaState::types(types)
        };
        let node = camera_node(types.camera_type).unwrap_or(CamNode::Normal);
        let shared = Shared::new(hinge, &i.presets);
        let mut c = Self::base(ctx.steps, shared, meta, node, rig, (Quat::IDENTITY, Vec3::ZERO));
        c.curr = c.update(ctx, i, dt, clip);
        c.prev = c.curr;
        // the start camera, the only writer of the blend reset, does not run here
        c.meta.trigger_blend_reset = false;
        c
    }

    /// The gameplay camera after the NIS of `before`: its first execution on what the NIS left (`camera.md` §3, §9;
    /// `nis.md` §3), with the actor's game state as it is. `rider` is the step before's (`VEC_TargetPosition`).
    fn after_nis(
        ctx: StepContext,
        i: &Inputs,
        (before, nis): (&Chase, NisRig),
        rider: Vec3,
        dt: f32,
        clip: Option<&CameraNoise>,
    ) -> Self {
        let (q, p) = nis.trajectory;
        info!(
            "chase camera: the gameplay camera after the NIS at step {}: the rig's Trajectory {p:.2}, CameraEye local \
             {:.2} / {:.3}, FOV {:.1}; INT_CameraType {}, its fallback {}, {} ticks in the intro camera",
            ctx.steps,
            nis.eye.1,
            nis.eye.0,
            nis.fov_deg,
            before.meta.camera_type,
            before.meta.fallback_type,
            before.meta.ticks_in_intro_cam
        );
        let rig = Channels { position: p, rotation: q, interest: p, fov_deg: nis.fov_deg };
        let mut shared = before.shared;
        // the point the start camera's hinge reset takes (`BLN_CameraForceHingeReset`)
        shared.hinge_reset = nis.start_position + nis.nis_orientation * WARP_HINGE_OFFSET;
        (shared.camera_pos, shared.camera_orientation) = (p, q);
        let mut c = Self::base(ctx.steps, shared, before.meta, CamNode::Start, rig, nis.eye);
        (c.run, c.camera_type_writes) = (before.run, before.camera_type_writes);
        c.ticks_since_collision = before.ticks_since_collision;
        (c.previous, c.camera_pos) = (Some(p), Some(p));
        // the NIS's executions ran the camera's target query too
        c.target = Some(rider);
        // `CameraUpdateSceneOp` at the NIS's executions: the op's byte took `BLN_NisActive`
        (c.start.in_nis, c.start.nis_active) = (true, true);
        c.curr = c.update(ctx, i, dt, clip);
        c.prev = before.curr;
        c
    }
}

/// [`Chase::take_camera_type`] on its parts: `writes` the writes the state `meta` has taken.
fn take_camera_type(meta: &mut MetaState, writes: &mut u64, camera: &ssx_physics::session::camera::CameraActor) {
    if camera.camera_type_writes != *writes {
        *writes = camera.camera_type_writes;
        if let Some(ty) = camera.camera_type {
            info!("chase camera: the objectives' INT_CameraType {ty}");
            meta.camera_type = ty;
        }
    }
}

/// The drop's `INT_CameraType` at the start: the objectives' last write since the camera actor's build (the
/// skydive's 6), else reverse on the reverse camera's drops, else normal (the viewer's `SSX_CAMERA_TYPE`:
/// [`Ride::viewer_camera_type`]).
fn initial_type(ride: &Ride) -> i32 {
    if let Some(ty) = ride.session.camera.camera_type {
        ty
    } else if ride.world().survival.avalanche.reverse_cam {
        CAMERA_TYPE_REVERSE
    } else {
        ride.viewer_camera_type.unwrap_or(CAMERA_TYPE_NORMAL)
    }
}

impl CamNode {
    /// The node's own tags (`SF_Camera`'s nodes' `__base` `TagCollectionSet`s; `camera.md` §5, §16): the start node's
    /// set is empty; every type node writes the hinge preset (the far node 24, the others 13).
    fn tags(self) -> &'static [CamTag] {
        use crate::camera::graph::{
            FAR_NODE_TAGS, NORMAL_NODE_TAGS, P15_NODE_TAGS, REVERSE_NODE_TAGS, TUTORIAL_NODE_TAGS,
        };
        match self {
            CamNode::Start => &[],
            CamNode::Normal => NORMAL_NODE_TAGS,
            CamNode::Reverse => REVERSE_NODE_TAGS,
            CamNode::P15 => P15_NODE_TAGS,
            CamNode::Far => FAR_NODE_TAGS,
            CamNode::Tutorial => TUTORIAL_NODE_TAGS,
        }
    }
}

fn camera_node(ty: i32) -> Option<CamNode> {
    match ty {
        CAMERA_TYPE_NORMAL => Some(CamNode::Normal),
        CAMERA_TYPE_REVERSE => Some(CamNode::Reverse),
        CAMERA_TYPE_15P => Some(CamNode::P15),
        CAMERA_TYPE_FAR => Some(CamNode::Far),
        CAMERA_TYPE_TUTORIAL => Some(CamNode::Tutorial),
        _ => None,
    }
}

/// The fraction a frame draws the two view snapshots at, the render clock's `t`: `ViewRenderObjState_InterpolateViews`
/// 0x828DC920 compares each view slot's header byte (+0x90, the camera manager's warp count; 0x828DC978…0x828DC984)
/// and where the two differ takes no blend — A while `t ≤ ½`, B above (`fcmpu`/`ble` 0x828DCA70: B from ½ exclusive,
/// where the render states' base interpolate takes B from ½ inclusive).
fn view_fraction(same: bool, t: f32) -> f32 {
    match (same, t > 0.5) {
        (true, _) => t,
        (false, false) => 0.0,
        (false, true) => 1.0,
    }
}

/// One render frame's main view: the snapshots' camera transforms, FOV and near plane interpolated (0x828E1F48 →
/// 0x828DC920, 0x828D9020, 0x828C22E8; `animation.md` §5.1).
fn render_blend(a: &Snapshot, b: &Snapshot, t: f32) -> Snapshot {
    let q = if a.rotation.dot(b.rotation) > 0.0 { b.rotation } else { -b.rotation };
    Snapshot {
        position: a.position.lerp(b.position, t),
        rotation: Quat::from_vec4(Vec4::from(a.rotation).lerp(Vec4::from(q), t)).normalize(),
        fov_deg: a.fov_deg + (b.fov_deg - a.fov_deg) * t,
        near: a.near + (b.near - a.near) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smooth close camera's hinge (PR #161): the disc's 4 m and 8 m become 8 m and 11 m; a value a package changed
    /// (one that differs from the disc's) stays the package's, each preset on its own; nothing else moves.
    #[test]
    fn the_smooth_close_camera_hinge_keeps_a_packages_value() {
        let d = CameraPresets::DISC;
        let p = close_follow(d);
        assert_eq!((p.p15_hinge, p.p15_hinge_air), (8.0, 11.0));
        assert_eq!(CameraPresets { p15_hinge: d.p15_hinge, p15_hinge_air: d.p15_hinge_air, ..p }, d, "only those two");
        let package = CameraPresets { p15_hinge: 5.5, ..d };
        assert_eq!((close_follow(package).p15_hinge, close_follow(package).p15_hinge_air), (5.5, 11.0));
        let package = CameraPresets { p15_hinge_air: 20.0, ..d };
        assert_eq!((close_follow(package).p15_hinge, close_follow(package).p15_hinge_air), (8.0, 20.0));
    }

    /// Two view snapshots of the same warp count blend at the clock's fraction; of different counts A is drawn up to ½
    /// and B only above it (0x828DCA70), where the render states' base interpolate takes B at ½ already.
    #[test]
    fn a_view_across_a_warp_takes_b_only_above_a_half() {
        assert_eq!([0.0, 0.3, 0.5, 0.7].map(|t| view_fraction(true, t)), [0.0, 0.3, 0.5, 0.7]);
        assert_eq!([0.0, 0.3, 0.5, 0.51, 1.0].map(|t| view_fraction(false, t)), [0.0, 0.0, 0.0, 1.0, 1.0]);
        assert_eq!(crate::ride::snapshot_fraction(false, 0.5), 1.0);
    }

    #[test]
    fn view_blend_is_shortest_path_nlerp() {
        let a = Snapshot { position: Vec3::ZERO, rotation: Quat::IDENTITY, fov_deg: 80.0, near: 0.5 };
        let b = Snapshot {
            position: Vec3::new(2.0, 0.0, 0.0),
            rotation: Quat::from_rotation_y(1.0),
            fov_deg: 90.0,
            near: 0.1,
        };
        assert_eq!(render_blend(&a, &b, 0.0), a);
        assert!(render_blend(&a, &b, 1.0).rotation.angle_between(b.rotation) < 1e-5);
        let flipped = Snapshot { rotation: -b.rotation, ..b };
        for blend in [render_blend(&a, &b, 0.5), render_blend(&a, &flipped, 0.5)] {
            assert!(blend.rotation.angle_between(Quat::from_rotation_y(0.5)) < 1e-5);
            assert!((blend.position.x - 1.0).abs() < 1e-6 && (blend.fov_deg - 85.0).abs() < 1e-5);
            assert!((blend.near - 0.3).abs() < 1e-6, "0x828C22E8 lerps the near plane");
        }
    }
}
