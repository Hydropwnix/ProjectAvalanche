use bevy::prelude::*;

use crate::camera::graph::{
    self as graph, CamTag, CameraNodeTags, CameraPresets, Channels, Flow, Inputs, Lowpass, Shared, TutorialInputs,
};
use crate::camera::{GAME_NEAR, GAME_REST_HFOV_DEG};
use crate::ride::Ride;
use crate::rider::anim::player_speed;
use crate::rider::skin::RiderRig;
use ssx_physics::session::camera::TutorialValues;

mod collision;
mod entry;
mod follow;
mod meta;
mod noise;
pub mod replay;
mod spectate;
mod update;

use collision::{Queries, TICKS_SINCE_COLLISION};
use follow::step;
pub use follow::{follow, toggle};
pub(crate) use follow::{fov_near, set_projection};
use meta::TutorialMetaFilters;
use noise::CarvingNoise;
pub use noise::{CameraNoise, load_noise};
pub use spectate::SpectateTarget;
#[cfg(feature = "scripts")]
pub use spectate::spectate_inputs_at;

pub fn load_presets(big_root: &std::path::Path) -> anyhow::Result<CameraPresets> {
    let (presets, problems) = CameraPresets::load(big_root)?;
    for problem in &problems {
        warn!("chase camera: a preset refused, the disc's value kept: {problem}");
    }
    let changed = presets.differences();
    if !changed.is_empty() {
        info!("chase camera: the presets a package changed: {}", changed.join(", "));
    }
    Ok(close_follow(presets))
}

// PORT(choice): the close camera's hinge stands 8 m behind the rider (11 m in the air), about as far back for its
// distance as the default camera's, so it no longer swings at every change of direction; the disc's: 4 m and 8 m. A
// value a package changed stays the package's.
fn close_follow(mut p: CameraPresets) -> CameraPresets {
    let d = CameraPresets::DISC;
    for (value, disc, ours) in [(&mut p.p15_hinge, d.p15_hinge, 8.0), (&mut p.p15_hinge_air, d.p15_hinge_air, 11.0)] {
        if *value == disc {
            *value = ours;
        }
    }
    p
}

pub fn register(app: &mut App) {
    app.init_resource::<ChaseCamera>().add_systems(FixedPostUpdate, step.run_if(resource_exists::<crate::ride::Ride>));
    crate::shell::level::scoped::<SpectateTarget>(app);
    crate::shell::level::scoped::<CameraNoise>(app);
}

pub fn reset_level(world: &mut World) {
    world.insert_resource(ChaseCamera::default());
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Snapshot {
    position: Vec3,
    rotation: Quat,
    fov_deg: f32,
    near: f32,
}

pub(crate) const CAMERA_TYPE_15P: i32 = 4;
pub(crate) const CAMERA_TYPE_REVERSE: i32 = 2;
const CAMERA_TYPE_TUTORIAL: i32 = 6;
const MAX_TICKS_IN_INTRO_CAM: f32 = 5.0;

const TYPE_TRANSITION_SPEED_SET: f32 = 0.015;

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
    snap: bool,
    cycle_index: i32,
    trigger_blend_reset: bool,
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

#[derive(Clone, Copy, Debug, Default)]
struct MetaFilters {
    roll: Lowpass<f32>,
    fov: Lowpass<f32>,
    velocity: Lowpass<Vec3>,
    pivot: Lowpass<Vec3>,
}

#[derive(Clone, Debug)]
struct NodeGraph {
    node: CamNode,
    flow: Flow,
    meta3p: MetaFilters,
    meta15: MetaFilters,
    meta_tutorial: TutorialMetaFilters,
    shake_time: f32,
    carving: CarvingNoise,
    wipeout_time: f32,
}

impl NodeGraph {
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
    fn default() -> Self {
        Self::entered(CamNode::Start, 0.0)
    }
}

const DEFAULT_TAKE_TICKS: f32 = 8.0;

fn take_blend_curve(node: CamNode) -> (f32, i64) {
    match node {
        CamNode::Far => (6.0, 0),
        CamNode::Reverse => (0.0, 0),
        CamNode::Start | CamNode::Normal | CamNode::P15 | CamNode::Tutorial => (DEFAULT_TAKE_TICKS, 0),
    }
}

#[derive(Clone, Copy, Debug)]
struct TakePose {
    channels: Channels,
    eye: (Quat, Vec3),
}

impl TakePose {
    fn blend(&self, old: &TakePose, w: f32) -> TakePose {
        TakePose {
            channels: graph::blend(&self.channels, &old.channels, w),
            eye: noise::blend_eye(self.eye, old.eye, w),
        }
    }
}

#[derive(Clone, Debug)]
struct TakeBlend {
    elapsed: f32,
    ticks: f32,
    curve: i64,
    old: TakeOld,
}

#[derive(Clone, Debug)]
enum TakeOld {
    Left { graph: Box<NodeGraph>, blend: Option<Box<TakeBlend>>, ticks: f32, curve: i64 },
    Frozen(TakePose),
}

impl TakeBlend {
    fn weight_after(elapsed: f32, ticks: f32, curve: i64) -> f32 {
        let t = if ticks <= 0.0 { 1.0 } else { elapsed / ticks };
        ssx_assets::anim_eval::curve_weight(t, curve)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CamNode {
    Start,
    Normal,
    Reverse,
    P15,
    Far,
    Tutorial,
}

const CAMERA_TYPE_NORMAL: i32 = 0;
pub(crate) const CAMERA_TYPE_FAR: i32 = 5;

#[derive(Clone, Copy, Debug)]
struct StartState {
    iterations: f32,
    state: bool,
    complete: bool,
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

#[derive(Clone, Copy, Debug)]
struct NisRig {
    trajectory: (Quat, Vec3),
    eye: (Quat, Vec3),
    fov_deg: f32,
    interest: Vec3,
    near: Option<f32>,
    nis_orientation: Quat,
    start_position: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wipeout {
    None,
    OnWeight,
    Always,
}

#[derive(Clone, Copy, Debug)]
struct NoiseSignals {
    carving: (f32, f32),
    wipeout: (f32, f32),
}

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
    eye: (Quat, Vec3),
    start: StartState,
    near: f32,
}

impl CamSnapshot {
    fn blend_pose(&self, nb: &CamSnapshot, alpha: f32) -> (Channels, (Quat, Vec3)) {
        let rig = crate::camera::graph::blend(&self.pose, &nb.pose, alpha);
        let (q, t) = self.eye;
        let to = if q.dot(nb.eye.0) > 0.0 { nb.eye.0 } else { -nb.eye.0 };
        let eye = (Quat::from_vec4(Vec4::from(q).lerp(Vec4::from(to), alpha)).normalize(), t.lerp(nb.eye.1, alpha));
        (rig, eye)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Logs {
    update: bool,
    noise: bool,
    avalanche: bool,
}

impl Logs {
    fn from_env() -> Self {
        let on = |key| crate::render::post::env_is(key, "on");
        Self { update: on("SSX_CAMERA_LOG"), noise: on("SSX_CAMERA_NOISE_LOG"), avalanche: on("SSX_AVALANCHE_LOG") }
    }
}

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

pub struct Chase {
    shared: Shared,
    meta: MetaState,
    graph: NodeGraph,
    take: Option<TakeBlend>,
    metac: MetaFilters,
    node_tags: CameraNodeTags,
    rig: Channels,
    near: f32,
    ticks_since_collision: f32,
    previous: Option<Vec3>,
    camera_pos: Option<Vec3>,
    target: Option<Vec3>,
    queries: Queries,
    snapshots: Vec<Option<CamSnapshot>>,
    rewinding: bool,
    steps: u64,
    prev: Snapshot,
    curr: Snapshot,
    view_warps: (u32, u32),
    start: StartState,
    camera_type_writes: u64,
    nis_rig: Option<NisRig>,
    eye: (Quat, Vec3),
    nis: bool,
    entry: Option<entry::EntryBlend>,
    exited: bool,
    spectating: Option<u16>,
    logs: Logs,
}

#[derive(Resource, Default)]
pub struct ChaseCamera(Option<Chase>);

impl ChaseCamera {
    pub fn reverse_camera(&self) -> Option<Quat> {
        let c = self.0.as_ref()?;
        (c.graph.node == CamNode::Reverse && !c.nis).then_some(c.shared.camera_orientation)
    }

    pub fn photo_target(&self) -> Option<Vec3> {
        let c = self.0.as_ref()?;
        c.target.filter(|t| t.is_finite() && !c.nis && !c.exited && c.spectating.is_none())
    }
}

fn inputs(ride: &Ride, rig: Option<&mut RiderRig>) -> Inputs {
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
        presets: camera_presets(ride),
    }
}

fn camera_presets(ride: &Ride) -> CameraPresets {
    let p = &ride.camera_presets;
    CameraPresets { avalanche_intensity_preset: ride.session.camera.avalanche_intensity(p), ..*p }
}

const WARP_HINGE_OFFSET: Vec3 = Vec3::new(0.0, 2000.0, -100.0);

impl Chase {
    fn take_camera_type(&mut self, camera: &ssx_physics::session::camera::CameraActor) {
        if camera.camera_type_writes != self.camera_type_writes {
            self.camera_type_writes = camera.camera_type_writes;
            if let Some(ty) = camera.camera_type {
                info!("chase camera: the objectives' INT_CameraType {ty}");
                self.meta.camera_type = ty;
            }
        }
    }

    fn restore_fallback(&mut self, saved: i32) {
        if self.meta.camera_type != CAMERA_TYPE_REVERSE {
            info!("chase camera: the race start's INT_CameraFallbackType {saved} (the profile's camera type)");
            self.meta.fallback_type = saved;
        }
    }

    fn base(steps: u64, shared: Shared, meta: MetaState, node: CamNode, rig: Channels, eye: (Quat, Vec3)) -> Self {
        let none =
            Snapshot { position: Vec3::ZERO, rotation: Quat::IDENTITY, fov_deg: GAME_REST_HFOV_DEG, near: GAME_NEAR };
        let graph = NodeGraph::entered(node, shared.carving_weight);
        Self {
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
            logs: Logs::from_env(),
        }
    }

    fn new(ride: &Ride, i: &Inputs, view: Snapshot, clip: Option<&CameraNoise>) -> Self {
        let dt = if ride.steps == 0 { 0.0 } else { ride.step().1 };
        let mut c =
            Self::without_nis(StepContext::of(ride), ride.state.level_start, initial_type(ride), i, view, dt, clip);
        c.camera_type_writes = ride.session.camera.camera_type_writes;
        c
    }

    fn without_nis(
        ctx: StepContext,
        level_start: Vec3,
        ty: i32,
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
            camera_type: ty,
            gs_camera_type: ty,
            camera_type_last: ty,
            fallback_type: ty,
            ..MetaState::default()
        };
        let node = camera_node(ty).unwrap_or(CamNode::Normal);
        let shared = Shared::new(hinge, &i.presets);
        let mut c = Self::base(ctx.steps, shared, meta, node, rig, (Quat::IDENTITY, Vec3::ZERO));
        c.curr = c.update(ctx, i, dt, clip);
        c.prev = c.curr;
        c.meta.trigger_blend_reset = false;
        c
    }

    fn after_nis(ride: &Ride, i: &Inputs, nis: NisRig, last: Snapshot, clip: Option<&CameraNoise>) -> Self {
        let (q, p) = nis.trajectory;
        info!(
            "chase camera: the gameplay camera after the NIS at step {}: the rig's Trajectory {p:.2}, CameraEye local \
             {:.2} / {:.3}, FOV {:.1}",
            ride.steps, nis.eye.1, nis.eye.0, nis.fov_deg
        );
        let rig = Channels { position: p, rotation: q, interest: p, fov_deg: nis.fov_deg };
        let mut shared = Shared::new(nis.start_position + nis.nis_orientation * WARP_HINGE_OFFSET, &i.presets);
        (shared.camera_pos, shared.camera_orientation) = (p, q);
        let ty = initial_type(ride);
        let meta = MetaState {
            camera_type: ty,
            gs_camera_type: ty,
            camera_type_last: ty,
            fallback_type: ty,
            ..MetaState::default()
        };
        let mut c = Self::base(ride.steps, shared, meta, CamNode::Start, rig, nis.eye);
        c.camera_type_writes = ride.session.camera.camera_type_writes;
        (c.previous, c.camera_pos) = (Some(p), Some(p));
        c.target = Some(ride.previous_step().traj);
        (c.start.in_nis, c.start.nis_active) = (true, true);
        let dt = if ride.steps == 0 { 0.0 } else { ride.step().1 };
        c.curr = c.update(StepContext::of(ride), i, dt, clip);
        c.prev = last;
        c
    }
}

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

fn view_fraction(same: bool, t: f32) -> f32 {
    match (same, t > 0.5) {
        (true, _) => t,
        (false, false) => 0.0,
        (false, true) => 1.0,
    }
}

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
