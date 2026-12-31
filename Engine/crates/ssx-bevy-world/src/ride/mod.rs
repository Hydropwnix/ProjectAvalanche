//! The ride: the rider simulated by `ssx_physics` on the loaded track (`board-physics.md` §16) in `FixedUpdate` at
//! [`SIM_HZ`], driven by the pad, the keyboard or a scripted player, drawn as the game's renderer interpolates it
//! (`animation.md` §5.1); the event, the intro and outro NIS, the wingsuit, survival and the gear's look
//! (`nis.md`, `wingsuit.md`, `survival.md` §16–§17). Viewer keys, test switches and the screenshot ride:
//! `Docs/architecture/game-shell.md` §11.

use bevy::prelude::{
    App, Assets, DetectChangesMut, FixedUpdate, Image, IntoScheduleConfigs, KeyCode, PostUpdate, PreUpdate, Quat, Res,
    ResMut, Resource, RunFixedMainLoop, RunFixedMainLoopSystems, Update, Vec2, Vec3, World, debug, info, not,
    resource_exists, warn,
};
use ssx_assets::postfx_overlay::OverlayDrop;
use ssx_physics::SIM_HZ;
use ssx_physics::rewind::RewindPad;
use ssx_physics::rider::{Input, RiderState, TRAJECTORY_HEIGHT_DOF, TrickInput, World as PhysicsWorld};
use ssx_physics::session::{Execution, Session};

use crate::camera::CameraMode;
use crate::rider::skin::LoadedRider;
use crate::rider::visual::{self as rider_visual, LoadedBoard};
pub use clock::PausedFrames;
use clock::{fixed_step, frame_step, place_rider, report};
pub use controls::viewer_key_presses;
use controls::{PadLock, latch_frame, latch_frame_end};
use draw::{
    animate_rider, draw_rail_debug, light_gear, outro_fade, screen_effects, shade_rider, spawn_outro_fade,
    terrain_ripple, world_render,
};
// the shell's level tests look for them in its schedules (pull request #185)
pub use draw::{hide_viewer_hud, toggle_viewer_hud};
use hud::{GearHud, RiderLabel, spawn_hud, update_hud, update_trick_hud};
use scripted::AutoRewind;

pub mod bots;
mod clock;
mod controls;
mod draw;
pub mod helicopter;
mod hud;
mod key_player;
mod latch;
pub mod live;
// helicopter (content16)
mod map_intro;
mod pad_script;
mod ride_trace;
pub mod rumble;
mod scripted;
pub mod sim_clock;
mod sim_id;
pub(crate) mod snowballs;
mod start;
mod step;
mod strip;
mod tap_script;
mod workers;

// the ride's types the renderer reads too (`ssx_bevy_core::ride_shared`; pull request #185)
pub use pad_script::{PadScript, RideTest};
pub use ride_trace::RideTraceFile;
pub use sim_id::{ResultSimId, look_vertex_rows};
use ssx_bevy_core::ride_shared::{
    CasterContact, RideRenderState, RideRenderSync, RideStepSet, TerrainRipple, trajectory_rotation,
    viewer_event_choice,
};

/// The game's `R2` / `L2` matcher threshold (`GamepadButtonsMatchAsset`, tricks.md §2.1): `BLN_Pad_R2_Hold`,
/// `BLN_Pad_Grind` (L2 ∈ [0.5, 1]).
const TRIGGER_THRESHOLD: f32 = 0.5;
/// `BLN_Pad_L2_Hold`'s matcher (`ButtonL2 MATCH_HOLD`, button 12, `MatchType` 2): L2 ∈ [0.2, 1.0].
const L2_HOLD_MIN: f32 = 0.2;

/// A friend's ghost the drop screen requested (its picked friend row: UI value 0x85 of type 1,
/// `ssx_physics::session::bots::friend_ghost_request`).
#[derive(Clone, Debug)]
pub struct FriendGhost {
    /// The Locker content id the row names (+0x8C).
    pub id: i32,
    /// The row's name (+0x00).
    pub name: String,
    /// The fetched ghost; `None`: its fetch or its read failed — the request stands without a racer.
    pub replay: Option<ssx_assets::ghosts::GhostReplay>,
}

/// Everything a ride needs, built off the app.
pub struct RideSetup {
    pub world: PhysicsWorld,
    pub spawn: (Vec3, Vec3),
    /// The spawn is the drop's start locator (no `--spawn`): the event's intro NIS can start there.
    pub drop_start: bool,
    /// The extracted archives and the rider's name (the intro's bundles).
    pub big_root: std::path::PathBuf,
    pub character: String,
    // resources (net6)
    /// The key a session's wire names the rider by (`Appearance::character`: a server resource's rider by its content
    /// key, any other by its stand-in's name, `GameContent::appearance_key`).
    pub wire_key: u32,
    /// The track and the drop (`ge_drop` key).
    pub track: String,
    pub drop_key: Option<u32>,
    /// The disc track whose vaults the racers' rigs read (`None`: a map's new track, `ge_attribdb` alone) and the drop's
    /// entry of the world's start lists (`World::starts`), where they stand before the race
    /// (`ssx_physics::session::bots::RacerLevel`).
    pub vault_track: Option<String>,
    pub start_index: Option<usize>,
    /// `--ride-input`: fixed controls, live input ignored.
    pub fixed_input: Option<Input>,
    /// `--ride-jump N,…`: the jump button's release steps ([`jump_held`]).
    pub jump_release: Vec<u32>,
    /// `--ride-air SPIN,FLIP`: the left stick in the air and on the jump's release step.
    pub air_input: Option<Vec2>,
    /// `--ride-steer-from S`: the fixed controls' stick x only from S seconds of the ride on (centred before).
    pub steer_from: Option<f32>,
    /// `--ride-grab DIR` / `--ride-tweak`: the right stick / R2 held in the air (classic: X).
    pub grab: Option<Vec2>,
    pub tweak: bool,
    /// `--ride-shoulders SET`: the classic scheme's shoulder buttons held in the air (LB, RB, LT, RT).
    pub shoulders: Option<[bool; 4]>,
    /// `--ride-boost`: R2 held fully on the ground.
    pub boost: bool,
    /// `--ride-boost-meter N`: `FLT_Boost` at spawn (a test setup; the game's starts at 0).
    pub boost_meter: f32,
    /// `--screenshot --frames N`: one step per drawn frame, N steps.
    pub screenshot_steps: Option<u32>,
    pub board: Option<LoadedBoard>,
    /// The character drawn on the board (`None`: a placeholder capsule).
    pub rider: Option<LoadedRider>,
    /// `--camera` was given: start with the fly camera there (Tab: chase camera).
    pub fly_camera: bool,
    pub load_secs: f32,
    /// The game shell's level: the launched event's `ui_drop` key (`None`: `SSX_RIDE_EVENT`), the collected geotags.
    pub event_key: Option<u32>,
    /// The TU's Freeride (`Docs/research/dlc.md` §8.7, `ssx_physics::event::EventSetup::free_ride`): the drop's event
    /// with TU2's flag set — no explore ghosts or objective messages, the meters-only HUD, a heli-pickup loop at the
    /// finish instead of the results.
    pub free_ride: bool,
    pub collected_geotags: Vec<u64>,
    pub game: bool,
    /// The classic controls (`FE` settings 0x1F0); the trick scene op's, the press's and the HUD's scheme.
    pub classic: bool,
    /// `--autoplay`: the scripted player ([`autoplay_input`]).
    pub autoplay: bool,
    /// The game shell's game setup, equipped and worn ([`Ride::new`]).
    pub setup: Option<ssx_physics::gear::GameSetup>,
    /// The run-time items' own textures and looks per gear item of the setup (`content.md` §31.5).
    pub looks: Vec<(ssx_assets::character::GearItem, ssx_content::item::ItemDraw)>,
    /// The profile's range visits after this drop's load: the intro's path ([`Ride::new`]).
    pub intro_visits: Option<u32>,
    pub own_tombstone: Option<ssx_physics::session::tombstones::OwnRecord>,
    /// A connected ride's geotags: the online manager's lists for the spawn (0x8244B7B8); `None` the disc's rows.
    pub online_geotags: Option<ssx_physics::session::geotags::OnlineRide>,
    /// The profile's online collected set (the render walk's skip, 0x82448F28).
    pub online_collected_geotags: Vec<u64>,
    /// The player's own ghost of the drop: its slot in the ghosts save (the drop screen's request, type 4) and its replay
    /// (`shell::game_mode::ghosts`; `None`: the load failed or was cancelled — the request stands).
    pub own_ghost: Option<(usize, Option<ssx_assets::ghosts::GhostReplay>)>,
    /// A friend's ghost of the drop: the drop screen's picked friend row in the own row's place
    /// (`shell::game_mode::stage`); `None`: no friend's row picked.
    pub friend_ghost: Option<FriendGhost>,
    /// A live (network) session's rules ([`live`]); `None` in single player.
    pub live: Option<live::LiveRules>,
    /// The flow manager's game mode at the launch (`shell::level::RideOptions::game_mode`).
    pub game_mode: Option<i64>,
    /// The sim content id of the content the ride was loaded with, when a package changes a simulation kind (M9:
    /// `ssx_assets::content::data::simid::result_sim_id`); the result records it with the rows of the look hooks
    /// with a vertex hook a run draws ([`ResultSimId`]).
    pub sim_content_id: ResultSimId,
    /// `rewinds.history`'s rings, reserved before the sim content id was made (`shell::level::rewind_rings`); the
    /// session takes them (`Session::apply_rewind_switches`). `None`: the game's history, or a refusal (then the
    /// world's switches hold the game's 15 s).
    pub rewind_rings: Option<ssx_physics::session::RewindRings>,
    // maps (M8b)
    /// A map's ride (`None`: a disc drop's).
    pub map: Option<MapRide>,
    /// The asset viewer's test gear and rail debug ([`ssx_bevy_core::world_bridge::ViewerRide`]; the game's: none).
    pub viewer: ssx_bevy_core::world_bridge::ViewerRide,
}

// maps (M8b)
/// A map's ride (`ssx_physics::map`, `Docs/architecture/content.md` §24): its gates and its event's static part (no
/// event of the disc: no targets, rivals, intro, geotags or heli jump; M8c's gamemodes bring them).
#[derive(Clone, Debug)]
pub struct MapRide {
    pub id: ssx_content::ContentId,
    pub title: String,
    pub gates: ssx_physics::map::Gates,
    pub setup: ssx_physics::event::EventSetup,
    /// `--autoplay`'s player on a map (`ride_sim --map`'s: the same steps) and the run's fingerprint.
    pub player: ssx_physics::map::MapPlayer,
    /// The run's finish was logged (its fingerprint taken).
    pub finished: bool,
    /// Its `marker` nodes, drawn with the scripts' markers (`ssx_bevy_script`).
    pub markers: Vec<MapMarker>,
    /// What the map draws (its terrain, props and markers: vertices, triangles), the share of the level's drawn budget
    /// the scripts' markers do not get.
    pub drawn: (u64, u64), // gamemodes (M8c)
    /// The mode it is ridden in (`content.md` §26): set by the level's load.
    pub mode: Option<MapRideMode>,
    // helicopter (content16)
    /// Its helicopter with `intro = "heli"` (`ssx_physics::map::MapHeli`): the intro, the flight, the heli pickup.
    pub heli: Option<std::sync::Arc<ssx_physics::map::MapHeli>>,
    // entities (content16)
    /// Its placed disc objects as scene instances (the prop's index, the game object's key, the placement): their
    /// particle and light nodes drawn as a drop's placed objects' are, an entity's switched by its controller.
    pub placed: Vec<(u32, u32, ssx_assets::track_objects::Placement)>,
}

// gamemodes (M8c)
/// A map ride's mode: its name (a built-in mode's or a gamemode's id), a gamemode's title, its rules.
#[derive(Clone, Debug)]
pub struct MapRideMode {
    pub name: String,
    pub title: Option<String>,
    pub rules: ssx_content::gamemode::Rules,
    /// The gamemode package's id (`None`: a built-in mode).
    pub gamemode: Option<ssx_content::ContentId>,
}

impl MapRideMode {
    pub fn of(m: &ssx_assets::content::gamemodes::ResolvedMode) -> Self {
        MapRideMode {
            name: m.choice.name(),
            title: m.gamemode.as_ref().map(|g| g.value.title.clone()),
            rules: m.rules.clone(),
            gamemode: m.gamemode.as_ref().map(|g| g.id.clone()),
        }
    }
}

/// A map's marker (a `marker` node, `Docs/architecture/content.md` §24.2): its look resolved at the load, where it
/// stands and its heading (degrees about +Y, 0 facing +Z: the node's +Z turned about +Y).
#[derive(Clone, Debug)]
pub struct MapMarker {
    // gamemodes (M8c)
    /// Its node's name (the host's element id for it).
    pub node: String,
    pub look: std::sync::Arc<ssx_assets::content::markers::MarkerLook>,
    pub position: [f32; 3],
    pub heading: f32,
}

impl MapRide {
    /// The ride of map `id`; `SSX_MAP_FALL_AT=S` turns `--autoplay`'s player off the slope at S ride seconds.
    pub fn new(
        id: ssx_content::ContentId,
        title: String,
        gates: ssx_physics::map::Gates,
        setup: ssx_physics::event::EventSetup,
    ) -> MapRide {
        let fall_at =
            std::env::var("SSX_MAP_FALL_AT").ok().and_then(|v| v.parse::<f32>().ok()).filter(|t| t.is_finite());
        let player = ssx_physics::map::MapPlayer::new(fall_at);
        MapRide {
            id,
            title,
            gates,
            setup,
            player,
            finished: false,
            markers: Vec::new(),
            drawn: (0, 0),
            mode: None,
            heli: None,
            placed: Vec::new(),
        }
    }

    /// Where the next gate is (its centre), else the finish's: `--autoplay`'s target on a map.
    pub fn target(&self, world: &PhysicsWorld) -> Option<Vec3> {
        let gate = self.gates.checkpoints.get(self.gates.next).map(|v| v.centre);
        gate.or_else(|| self.gates.finish.and_then(|i| world.triggers.volumes.get(i)).map(|v| v.centre))
    }
}

/// What is drawn of a physics step.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// The trajectory point P (`RiderState::traj`): the game's `AITrajectory` joint.
    pub traj: Vec3,
    /// The trajectory orientation as `AITrajectory`'s rotation, `T·q_y(−π/2)`.
    pub traj_rot: Quat,
    /// The ground joint and the `AlignmentFrame`: the viewer's board without the character.
    pub board: Vec3,
    pub board_rot: Quat,
    /// The ground contact the character's render state keeps of the step, for the contact shadow.
    pub contact: CasterContact,
    /// The render state's header word +0x10: the steps whose render-state write found `BLN_WarpedThisFrame` (game
    /// state 0x92) set, counted by `CharacterEntity_RenderObjState` 0x829A3DA8 (0x829A40F0…0x829A4124, through the
    /// NIS-actor component's slot +8 0x82AB7E38). Two snapshots whose counts differ are not blended
    /// ([`drawn_fraction`]).
    pub warps: u32,
    /// The render state's mesh mask +0x20 (a bit per mesh of the entity's model groups, 0x829A3AB0): every mesh, less
    /// those reached through the boarder's `Goggles` and `OxygenTank` slots while the player's `BLN_HideGoggles` (game
    /// state 0x69) holds at the write (`CharacterEntity_RenderObjState` 0x829A4134…0x829A4190; the list +0x944 built by
    /// 0x829A41A8). The port keeps the flag; the meshes are the drawn rider's ([`same_header`]).
    pub hide_goggles: bool,
    /// Whether this is a step's snapshot of the render state. The state a level start or a restart builds is not:
    /// the level's render objects are made again (constructor 0x829F43E0), so no snapshot before the first step holds
    /// their block (0x829E1B70 → 0x829E20E8: 0xFFFFFFFF) and the first step's frames read that step alone
    /// (0x829F31D0: A absent → B through slot +0x20).
    pub snapshot: bool,
    /// The camera on foot (`rider.onFoot`; the default without a walk).
    pub foot: FootView,
}

/// The camera on foot at a step (`ssx_physics::foot::FootCamera`, against the trajectory point) and how much of it the
/// view takes (0 on the board, 1 on foot, between while stepping off or on and opening or folding the wingsuit); the
/// aim narrows the field of view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FootView {
    pub weight: f32,
    pub eye: Vec3,
    pub target: Vec3,
    pub aim: f32,
}

impl FootView {
    /// The rider's at the step (the default without a state on foot).
    pub fn of(s: &RiderState) -> Self {
        use ssx_physics::foot::MOUNT_TIME;
        let Some(foot) = s.foot.as_deref() else { return FootView::default() };
        let (w, weight) = match (&foot.walk, &foot.flying, &foot.left) {
            (Some(w), ..) => (w, (w.since / MOUNT_TIME).min(1.0 - foot.flight).min(1.0)),
            (None, Some(f), _) => (f, 1.0 - foot.flight),
            (None, None, Some(l)) => (l, 1.0 - (l.since / MOUNT_TIME).min(1.0)),
            (None, None, None) => return FootView::default(),
        };
        let up = if w.grounded { w.normal } else { Vec3::Y };
        let at = if foot.walk.is_some() { w.traj() } else { w.soles() + up * TRAJECTORY_HEIGHT_DOF };
        FootView { weight, eye: w.camera.eye - at, target: w.camera.target - at, aim: w.aim }
    }

    /// Between two steps' views (`t` 0 … 1); a view without weight takes the other's camera.
    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let (a, b) = match (self.weight > 0.0, to.weight > 0.0) {
            (false, _) => (to, to),
            (_, false) => (self, self),
            _ => (self, to),
        };
        FootView {
            weight: self.weight + (to.weight - self.weight) * t,
            eye: a.eye.lerp(b.eye, t),
            target: a.target.lerp(b.target, t),
            aim: a.aim + (b.aim - a.aim) * t,
        }
    }
}

/// The fraction a drawn frame takes snapshots `a` and `b` at, the render clock's `t`: the base interpolate 0x829F4780
/// compares their headers ([`same_header`]) and where they differ draws the nearer one as a whole — A below ½
/// ([0x820083EC], state +0x8 = 2), else B (+0x8 = 3) — and the pose block and the caster take that fraction, 0 or 1
/// (0x829F2BE0, 0x829CCF88). Without an older snapshot B is read alone ([`Pose::snapshot`]): 1. `hideable`: the drawn
/// rider has meshes `BLN_HideGoggles` hides.
pub fn drawn_fraction(a: &Pose, b: &Pose, t: f32, hideable: bool) -> f32 {
    if a.snapshot { snapshot_fraction(same_header(a, b, hideable), t) } else { 1.0 }
}

/// The header words the base interpolate compares (0x829F4780 → 0x829F4B70: +0xC, +0x10, +0x14, +0x20): the warp count
/// ([`Pose::warps`]) and the mesh mask ([`Pose::hide_goggles`]), which differ only where the rider has meshes the flag
/// hides (`hideable`). +0xC stays 1 (the constructor 0x829F43E0, the reset 0x829F4178), and nothing changes the model
/// set whose hash +0x14 holds during a ride (`animation.md` §5.1).
pub fn same_header(a: &Pose, b: &Pose, hideable: bool) -> bool {
    a.warps == b.warps && (!hideable || a.hide_goggles == b.hide_goggles)
}

/// The base interpolate's fraction (0x829F4780) for two render-state snapshots whose headers are `same` or not, at the
/// render clock's `t`: `t`, else A below ½ and B from ½ — the rider's ([`drawn_fraction`]) and the helicopter's
/// (`GameObjectEntity_RenderObjState` 0x829C84D8 writes its header's warp count as the character's does).
pub fn snapshot_fraction(same: bool, t: f32) -> f32 {
    match (same, t < 0.5) {
        (true, _) => t,
        (false, true) => 0.0,
        (false, false) => 1.0,
    }
}

enum Clock {
    Fixed,
    /// A screenshot ride: one step every `sub` drawn frames once the
    /// scene is drawn (`SSX_RIDE_SUBFRAMES`, `grinds.md` §15).
    PerFrame {
        started: bool,
        remaining: u32,
        sub: u32,
        drawn: u32,
        phase: u32,
    },
}

/// A drawn frame of a screenshot ride: its index, its place among its step's frames, whether its step ran now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawnFrame {
    pub index: u32,
    pub phase: u32,
    pub sub: u32,
}

/// The outro of a ride: its NIS's scenes and whether the objective's `DO_PlayNis` started it.
pub struct OutroRun {
    pub playing: bool,
    pub assets: Option<std::sync::Arc<ssx_physics::nis::IntroAssets>>,
    /// `INT_TrackEndReaction` (0 win, 1 neutral, 2 lose).
    pub reaction: Option<i64>,
}

#[derive(Resource)]
pub struct Ride {
    /// Read only once the ride is made (shared with the client scripts' ground reads, `ssx_bevy_script`).
    world: std::sync::Arc<PhysicsWorld>,
    /// The camera graphs' presets as the ride read them (`anim_all.cba` with the packages' records applied, each
    /// checked against its bound: `crate::camera::chase::load_presets`), fixed for the ride.
    pub camera_presets: crate::camera::graph::CameraPresets,
    /// The viewer's `SSX_CAMERA_TYPE` (`ssx_bevy_core::world_bridge::ViewerCamera`), set where the ride is inserted;
    /// the game has none.
    pub viewer_camera_type: Option<i32>,
    /// The level's first build of its scripts on the async compute pool ([`Ride::build_scripts_ahead`]) until the
    /// first execution takes it.
    scripts_task: Option<bevy::tasks::Task<std::thread::Result<ssx_physics::session::ScriptsBuild>>>,
    spawn: (Vec3, Vec3),
    /// The event's intro NIS (`ssx_physics::nis`; `SSX_INTRO=off`: the
    /// default level start), and whether the graph has it.
    pub intro: Option<std::sync::Arc<ssx_physics::nis::IntroAssets>>,
    /// The short path's intro a restart takes ([`Ride::respawn`]).
    intro_short: Option<std::sync::Arc<ssx_physics::nis::IntroAssets>>,
    // world (modworld1)
    /// The place the next restart starts the rider at: a server script's `spawnRider` (the default level start there,
    /// no intro: [`Ride::place_next`]); taken by the restart.
    placed: Option<(Vec3, Vec3)>,
    big_root: std::path::PathBuf,
    /// [`RideSetup::sim_content_id`], with the run's look rows ([`sim_id::look_vertex_rows`]).
    sim_content_id: ResultSimId,
    // maps (M8b)
    /// [`RideSetup::map`]: its gates stepped after every execution, reset with the session.
    pub map: Option<MapRide>,
    /// [`RideSetup::vault_track`] and [`RideSetup::start_index`]: where the ride's racers stand before the race
    /// ([`Ride::racer_level`]).
    vault_track: Option<String>,
    start_index: Option<usize>,
    intro_graph: bool,
    /// The intro's cabin scene the rider's graph plays (`None`: the ready loop and the go).
    pub cabin_seen: Option<usize>,
    /// `BLN_DisableWorldRender` of the intro's current node: the world is not drawn.
    pub world_hidden: bool,
    /// The drop helicopter (`ssx_physics::helicopter`).
    pub heli: Option<ssx_physics::helicopter::Helicopter>,
    heli_flight: Option<std::sync::Arc<ssx_physics::helicopter::HeliFlightData>>,
    /// The outro's vista camera (`ssx_physics::outro::session_vista`), shown after the outro's cut.
    pub vista: Option<ssx_physics::outro::VistaCamera>,
    event_def: Option<ssx_physics::event::EventDef>,
    character: String,
    // resources (net6)
    wire_key: u32,
    /// The event's outro after the results (`ssx_physics::outro`); `SSX_OUTRO=off`.
    pub outro: Option<OutroRun>,
    /// The flow manager's game mode at the launch (`RideSetup::game_mode`; `None` without a front end).
    game_mode: Option<i64>,
    /// A NIS the frame's objectives bound in its first modules, taken over before its step.
    bind: step::HeadBind,
    pub state: RiderState,
    /// The render-state snapshots of the last two steps the renderer interpolates.
    prev: Pose,
    curr: Pose,
    /// Length of the newest step in ticks (`DT_TICKS × FLT_TimeDilation`).
    step_ticks: f32,
    /// How far the render clock is behind `curr` (s, 0 ≤ lag ≤ one step).
    render_lag: f32,
    render_steps: u64,
    pub render: Pose,
    /// Ride time of the drawn pose (s since the (re)spawn): the animation clock.
    pub render_time: f32,
    pub steps: u64,
    /// The rider's sequence `AudioEventTag`s of the recent executions, each with the execution's number (`steps`
    /// after it): the audio frame fires each execution's tags once ([`Ride::audio_view`]).
    pub(crate) audio_tag_log: ssx_bevy_audio::AudioTagLog,
    pub distance: f64,
    pub input: Input,
    pub tricks: TrickInput,
    fixed_input: Option<Input>,
    jump_release: Vec<u32>,
    air_input: Option<Vec2>,
    steer_from: Option<f32>,
    grab: Option<Vec2>,
    tweak: bool,
    shoulders: Option<[bool; 4]>,
    boost: bool,
    boost_meter: f32,
    /// The next step's right-trigger travel (`FLT_Pad_RTriggerMagnitude`): scales the boost.
    r2: f32,
    clock: Clock,
    report: bool,
    pub step_ms: f32,
    /// The scene-op list around the step (`ssx_physics::session`, `riding-logic.md` §12.3, §18).
    pub session: Session,
    rewind_pad: RewindPad,
    /// The controls on foot of the next step (`rider.onFoot`, [`controls::live_foot`]).
    foot_pad: ssx_physics::foot::FootPad,
    /// The scheme's Y is held from foot: off the board's controls until it is let go.
    foot_y: bool,
    /// The rider takes the women's strides on foot (the ride's rider, fixed at its start).
    foot_woman: bool,
    pub rewinding: bool,
    /// The grind button of the next step (`BLN_Pad_Grind`: L2 ∈ [0.5, 1]); with fixed controls held while
    /// `SSX_RIDE_GRIND=1`.
    l2: bool,
    /// `BLN_Pad_L2_Hold` of the next step (L2 ∈ [0.2, 1], both schemes): the surface analysis' `GrindInputAsset` and
    /// the graph's signal (the rewind's takeover reads the same matcher from the live read).
    l2_hold: bool,
    grind_fixed: bool,
    /// The rail debug draw (N; `SSX_RIDE_RAIL_DEBUG=1`).
    pub rail_debug: bool,
    last_grind_capture: f32,
    /// `BLN_BackwardsPortionOfRewind` (0x82C65A24…0x82C65A64, 0x82C65C34): playback running backwards or held.
    pub rewind_backwards: bool,
    /// The newest step's execution (the chase camera's part of the rewind); `None` before the first step.
    pub last_exec: Option<Execution>,
    press_script: Option<(bool, f32, f32)>,
    /// The wingsuit button of the next step (R1) and `SSX_RIDE_WINGSUIT`'s script state.
    r1: bool,
    /// The right stick's click of the next step (R3: the classic controls' oxygen tank).
    r3: bool,
    wingsuit_script: Option<(f32, f32)>,
    ws_pressed: Option<f32>,
    ws_deployed: Option<f32>,
    /// `SSX_RIDE_OXYGEN`'s tank button at the last step (for its log).
    oxygen_held: bool,
    last_press_capture: f32,
    /// The `motion_blur` post effect's cue counter (`DO_PostEffectCue`
    /// → 0x29058816 → 0x82FD4008); HUD only (no motion blur
    /// is drawn).
    pub motion_blur_cue: i32,
    /// The game shell holds the ride until its level is on screen.
    pub hold: bool,
    /// The game's pause holds the ride (`Session::paused_frame` runs instead).
    pub paused: bool,
    /// The pad's Back held now and at the last step, and `BLN_Pad_Back_Press` (the camera type, `camera.md` §5).
    back_held: bool,
    back_was: bool,
    pub back_press: bool,
    autoplay: bool,
    /// The classic controls (`BLN_ClassicControls`): the 15-entry shoulder tables and the classic buttons. The scheme
    /// as the last execution's score manager left it (`ssx_physics::executable::Executable::classic_controls`).
    classic: bool,
    /// The settings' scheme (UI 0x1F0 `SETTINGS_GAMEPLAY_ControllerScheme` == 1) the score manager writes into
    /// [`Self::classic`].
    scheme: bool,
    auto_rewind: AutoRewind,
    /// `--autoplay`: the steps it waited out in the intro's cabin scenes.
    autoplay_waited: u64,
    /// `--autoplay`: this step was one of them (no input, so none of its after-step bookkeeping).
    autoplay_sat_out: bool,
    /// `SSX_AUTOPLAY_KEYS`: the numpad keys the test player held at its last step (its log names each change).
    numpad_held: Vec<KeyCode>,
    /// `SSX_AUTOPLAY_KEY_REWIND`: where the scripted rewind stands, and the rewind's state as last logged.
    key_rewind: key_player::KeyRewindRun,
    key_rewind_state: ssx_physics::rewind::RewindState,
    /// `SSX_AUTOPLAY_KEY_HOLDS`: the keys it held at the last step and the last step's reads.
    key_holds: key_player::KeyHoldsRun,
    /// `--autoplay` with `SSX_COURSE=auto|ID`: the course-line player (`ssx_physics::harness::CoursePlayer`).
    course: Option<ssx_physics::harness::CoursePlayer>,
    course_logged: usize,
    course_clock: scripted::CourseClock,
    flare_pushes: usize,
    a_lock: PadLock,
    /// The keys and pad buttons as the steps poll them (`latch.rs`).
    latch: latch::PadLatch,
    /// The latch drops what the steps have not read at its next look (a network session's held pads or chat changed).
    flush_latch: bool,
    /// `--follow-prompts` read this step's controls already ([`Ride::read_by_test_player`]).
    step_read: bool,
    /// `SSX_RIDE_GRIND_HOLD`'s clock: when the running grind began, when the last ended.
    grind_since: Option<f32>,
    grind_ended: Option<f32>,
    messages_logged: f64,
    /// The drawn rider's gear (0x8293F298): the game setup's entries, else the equipped slots.
    pub loadout: ssx_assets::character::Loadout,
    /// The game setup the ride equipped (`None`: the event's loadout or a test switch).
    pub game_setup: Option<ssx_physics::gear::GameSetup>,
    /// A live session's rules ([`live`]): the ride steps under the pause with its pads released, and records its pose
    /// block after every execution; `None` in single player.
    pub live: Option<live::LiveRules>,
    /// A live session's pause: the pads read released (as the physics manager's latch after an event's end).
    pub pads_held: bool,
    /// A live session's chat entry or quick chat is open: the pads and the ride's keys read released as in the pause.
    pub chat_held: bool,
    /// A package holds the menu keys ([`Ride::hold_for_menu_keys`]): the pads and the ride's keys read released.
    keys_held: bool,
    pub pose_blocks: Option<ssx_physics::graph::LiveBlocks>,
    /// The landing rumble of the blocks the ghost recorder samples (`ssx_physics::session::recorder`): the rewind
    /// node's block of each execution whose rewind record ran (`RewindEntity_RecordRiderFxBlock` 0x82C75538).
    pub ghost_rumble: ssx_physics::graph::LandingRumble,
    /// What the executions left for the pads' motors ([`rumble`]).
    rumble: rumble::RumblePost,
    /// A live round's start at the level start ([`live::StartGate`]): set before every step by the network session.
    pub start_gate: live::StartGate,
    /// The step whose execution ended the level start's wait (the GO taken: the ready loop or the idle left), since the
    /// level's start or its last restart.
    pub go_step: Option<u64>,
    /// Where the terrain streaming measures from until gameplay is entered ([`Ride::stream_position`]).
    stream_start: Vec3,
    /// The terrain streaming measures from [`Ride::stream_start`] (since the level's load, a restart or a survive loop)
    /// rather than the camera (since `MsgEnteredGameplay`).
    stream_from_start: bool,
    /// PORT(choice): a Global Event's watcher: the terrain streaming follows the camera from the level's load (its own
    /// rider never enters gameplay). The console's game has no spectator.
    pub stream_with_camera: bool,
    /// The level's runs before this one ([`Ride::respawn`]: a restart shuts the level's entity down and builds it again,
    /// 0x823FF9F8 → 0x823FEB90): what belongs to that entity starts over ([`Ride::run`]).
    run: u32,
}

impl Ride {
    // entities (content16)
    /// A map's placed disc objects for the level's local lights (the game object's key, the placement; their light
    /// nodes after the drop's, `ssx_bevy_render::lighting::local::load_level`); none on a disc track.
    pub fn map_placements(&self) -> Vec<(u32, ssx_assets::track_objects::Placement)> {
        self.map.as_ref().map_or_else(Vec::new, |m| m.placed.iter().map(|&(_, key, p)| (key, p)).collect())
    }

    /// The terrain streaming's position while the streamer is its own provider (from the level's load, a restart or a
    /// survive loop until `MsgEnteredGameplay`: the drop's start, `start::stream_start`); `None` when it follows the
    /// camera (FMWorldManager +0x50, its +0x10 the camera's eye each frame, 0x824D1998).
    pub fn stream_from_start(&self) -> Option<Vec3> {
        (self.stream_from_start && !self.stream_with_camera).then_some(self.stream_start)
    }

    /// The run of the level: 0 from its load, one more at each restart ([`Ride::respawn`]). What the level's entity
    /// owns and a restart makes anew (the snow's deformation, `render::snow_tracks`) starts over when it changes.
    pub fn run(&self) -> u32 {
        self.run
    }

    /// The sim content id the run's result records: the load's, with the rows of the look hooks with a vertex hook
    /// the run draws (`None`: the base game's simulation and view).
    pub fn sim_content_id(&self) -> Option<&str> {
        self.sim_content_id.id()
    }

    /// The data folder's `big/` the ride was loaded from (its content's notices).
    pub fn big_root(&self) -> &std::path::Path {
        &self.big_root
    }

    pub fn world(&self) -> &PhysicsWorld {
        &self.world
    }

    /// Where the ride's racers stand before the race (`ssx_physics::session::bots::RacerLevel`): the vault track their
    /// rigs read, the drop's start list in the world.
    pub fn racer_level(&self) -> ssx_physics::session::bots::RacerLevel<'_> {
        ssx_physics::session::bots::RacerLevel {
            track: self.vault_track.as_deref(),
            starts: self.start_index.and_then(|i| self.world.starts.get(i)),
            world: &self.world,
        }
    }

    /// The level's first build of its scripts (`ssx_physics::session::ScriptsBuild`) started on the async compute pool
    /// from the session as it is now and the ride's world; the ride's first execution takes it ([`Ride::advance`]).
    // Docs/architecture/performance.md §46
    // PORT(choice): the objectives' sets A and B, the game start's other batches with the scene batch and the entities'
    // controllers are built on a thread from the level's start (the spawn frame: the flag store seeded, the loading
    // threads ended) instead of in the ride's first execution on the game thread, where they took 10.9–19.3 ms and made
    // the ride's first frame 25–37 ms (alps0101, Mount Eddie, the heli scene, an online race; untraced, development
    // laptop). The first execution takes the build only when it was made from its world, the session's inputs and the
    // content state as they are then (`ScriptsBuild::made_from`), else builds them as before. The console built them in
    // the first update of `FMGameScripting` (0x82379D40); its threads are not decoded.
    pub fn build_scripts_ahead(&mut self) {
        let inputs = ssx_physics::session::ScriptsInputs::of(&self.session);
        let world = std::sync::Arc::clone(&self.world);
        let pool = bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
        self.scripts_task = Some(pool.spawn(async move {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let start = std::time::Instant::now();
                let build = ssx_physics::session::ScriptsBuild::ahead(inputs, world);
                info!("objectives: the level's scripts built ahead in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
                build
            }))
        }));
    }

    /// The event the ride rides ([`Ride::new`]'s `ssx_physics::event::level_event`): the launched `ui_drop` in the game,
    /// [`viewer_event_choice`]'s in the asset viewer's `--ride`, none on a map.
    pub fn event_def(&self) -> Option<&ssx_physics::event::EventDef> {
        self.event_def.as_ref()
    }

    /// Switch the trick scene op, the press and the HUD between the standard and classic controls (a settings change
    /// during a ride: the gameplay message 0xFB0E809D → 0x824CE530 writes the scheme into `BLN_ClassicControls` at once;
    /// under a title update the score manager's next update applies its rule again, [`Self::classic`]).
    pub fn set_classic(&mut self, classic: bool) {
        (self.scheme, self.classic) = (classic, classic);
        self.state.tricks.classic = classic;
    }

    /// The controls the ride's step and HUD use (`BLN_ClassicControls`).
    pub fn classic(&self) -> bool {
        self.classic
    }

    /// The settings' controller scheme the ride was given ([`Self::set_classic`]): classic or standard.
    pub fn scheme(&self) -> bool {
        self.scheme
    }

    /// The ride's world, shared (read only).
    #[cfg(feature = "scripts")]
    pub fn world_arc(&self) -> std::sync::Arc<PhysicsWorld> {
        self.world.clone()
    }

    /// The newest step's drawn pose and its length in ticks: the chase camera's per-step inputs.
    pub fn step(&self) -> (&Pose, f32) {
        (&self.curr, self.step_ticks)
    }

    /// The render state of the step before the newest (the newest's again after a snap: a restart, a spawn).
    pub fn previous_step(&self) -> &Pose {
        &self.prev
    }

    /// The screenshot ride's current drawn frame (`None`: the interactive clock, or before the first).
    pub fn drawn_frame(&self) -> Option<DrawnFrame> {
        match self.clock {
            Clock::PerFrame { started: true, sub, drawn, phase, .. } if drawn > 0 => {
                Some(DrawnFrame { index: drawn - 1, phase, sub })
            }
            _ => None,
        }
    }

    pub fn render_frac(&self) -> f32 {
        (self.render_time * SIM_HZ - (self.steps as f32 - 1.0)).clamp(0.0, 1.0)
    }

    /// The render clock in steps: the newest step less the clock's lag behind it, the newest step itself when the clock
    /// is on it (the renderer then reads that step's snapshot alone, 0x829E17A0).
    pub fn render_steps(&self) -> f32 {
        self.steps as f32 - self.render_lag * SIM_HZ
    }

    pub fn live_clock(&self) -> bool {
        matches!(self.clock, Clock::Fixed)
    }

    /// Where the frame is drawn between the last two steps, 0 to 1.
    pub fn drawn_part(&self) -> f32 {
        (1.0 - (self.steps as f32 - self.render_time * SIM_HZ)).clamp(0.0, 1.0)
    }

    pub fn seconds(&self) -> f32 {
        self.steps as f32 / SIM_HZ
    }

    /// The rider ridden (its `character` name).
    pub fn character(&self) -> &str {
        &self.character
    }

    // resources (net6)
    /// The key a session's wire names the rider by ([`RideSetup::wire_key`]).
    pub fn wire_key(&self) -> u32 {
        self.wire_key
    }
}

/// A ride prepared off the app ([`prepare`]).
pub struct RideLoad {
    ride: Ride,
    board: Option<LoadedBoard>,
    body: Option<LoadedRider>,
    fly: bool,
    load_secs: f32,
    spawn: (Vec3, Vec3),
    /// The level's post-FX layers (`post::layers`).
    layers: Option<anyhow::Result<ssx_bevy_render::post::layers::LayersLoad>>,
    /// The drop's survival screen effects (`post::overlay`).
    overlay: Option<anyhow::Result<ssx_bevy_render::post::overlay::OverlayLoad>>,
    /// The pulse goggles' TOPOGRID (`post::topogrid`).
    topogrid: Option<anyhow::Result<ssx_bevy_render::post::topogrid::TopogridLoad>>,
    avalanche: Option<crate::avalanche::AvalancheScene>,
    noise: Option<crate::camera::chase::CameraNoise>,
    /// The landing ripple's tuning (`None`: no ripple).
    ripple: Option<ssx_physics::controllers::ripple::RippleTuning>,
    label: String,
}

impl RideLoad {
    /// The rider's, the board's and the avalanche's textures into the level's queue before its spawn.
    pub fn queue_images(&mut self, uploads: &mut ssx_bevy_render::uploads::LevelUploads, images: &mut Assets<Image>) {
        if let Some(b) = self.body.as_mut() {
            b.queue_images(uploads, images);
        }
        if let Some(b) = self.board.as_mut() {
            b.queue_images(uploads, images);
        }
        if let Some(a) = self.avalanche.as_mut() {
            a.queue_images(uploads, images);
        }
    }

    /// The post chain's textures (the survival overlay's maps, the TOPOGRID's grid) into the level's queue
    /// (`shell::level::LevelData::queue_textures`, after the other parts' textures).
    pub fn queue_post_images(
        &mut self,
        uploads: &mut ssx_bevy_render::uploads::LevelUploads,
        images: &mut Assets<Image>,
    ) {
        if let Some(Ok(o)) = self.overlay.as_mut() {
            o.queue_images(uploads, images);
        }
        if let Some(Ok(t)) = self.topogrid.as_mut() {
            t.queue_images(uploads, images);
        }
    }

    pub fn ride(&self) -> &Ride {
        &self.ride
    }

    // gamemodes (M8c)
    /// The ride, for a map's mode to finish its session (a survive-to-death run's loop: `shell::level::map`).
    pub fn ride_mut(&mut self) -> &mut Ride {
        &mut self.ride
    }

    pub fn avalanche(&self) -> Option<&crate::avalanche::AvalancheScene> {
        self.avalanche.as_ref()
    }

    /// What the rider's own effects read (`particles::LoadedParticles::load_effects`): the dressed character's summary,
    /// the ride's loadout and the rig's graph; `None` without a character.
    pub fn rider_effect_inputs(
        &self,
    ) -> Option<(&str, &ssx_assets::character::Loadout, &ssx_formats::crsf::SceneGraph)> {
        self.body.as_ref().map(|b| (b.summary.as_str(), &self.ride.loadout, b.rig()))
    }

    /// The ride's intro, else the NIS its helicopter was bound to: what the drawn helicopter flies.
    pub fn heli_intro(&self) -> Option<std::sync::Arc<ssx_physics::nis::IntroAssets>> {
        self.ride.intro.clone().or_else(|| self.ride.heli.as_ref().map(|h| h.assets.clone()))
    }
}

/// Builds the ride (any thread): the state, the outfit, the screen effects, the avalanche, the camera's noise clips.
pub fn prepare(
    mut setup: RideSetup,
    big_root: &std::path::Path,
    lighting: Option<&ssx_bevy_render::lighting::GameLighting>,
) -> anyhow::Result<RideLoad> {
    use anyhow::Context;
    // a network session needs the wall clock's steps (`multiplayer.md` §5.1)
    anyhow::ensure!(
        setup.live.is_none() || setup.screenshot_steps.is_none(),
        "a network session refuses the screenshot clock (one step per drawn frame): its steps follow the wall clock"
    );
    let board = setup.board.take();
    let mut body = setup.rider.take();
    let (load_secs, spawn, fly) = (setup.load_secs, setup.spawn, setup.fly_camera);
    let camera_presets = crate::camera::chase::load_presets(big_root)?;
    let mut ride = Ride::new(setup, camera_presets).context("no ground within 100 m below the spawn point")?;
    // the drawn outfit wears the equipped gear
    let loadout = &ride.loadout;
    if let Some(b) = body.as_mut().filter(|_| *loadout != ssx_assets::character::Loadout::default()) {
        match b.dress(loadout) {
            Ok(()) => info!("Ride: dressed in {:?} {:?}", loadout.items, loadout.descriptions),
            Err(e) => warn!("Ride: the loadout's gear meshes failed ({e:#}); default outfit"),
        }
    }
    // the intro's graph for the ride's first step (`Ride::step`), the short path's for the first step after a restart
    // `Docs/architecture/performance.md` §33
    // PORT(choice): the rider's graph builds the intro's graphs from the bundles read ahead (`start::read_ahead`) on
    // the level's loading thread, not in the ride's first step (or a restart's) on the game thread, where its build
    // took 36 ms of alps0101's first ride frame (58 ms) and 53 ms of Mount Eddie's (105 ms; development laptop,
    // `trace_chrome`). The graph is the same one (built from the same bundles, NIS, rig, bind pose and float DOFs); the
    // console's loader threads are not decoded.
    if let Some(b) = body.as_mut() {
        for intro in [ride.intro.as_ref(), ride.intro_short.as_ref()].into_iter().flatten() {
            if let Err(e) = b.build_intro_ahead(intro) {
                debug!("intro: its graph not built ahead ({e:#}): the step that binds it builds it");
            }
        }
    }
    // `PostFxIdle`'s transitions in list order: `ColdDrop`, `LowOxygenDrop`, `AvalancheDrop`
    let s = &ride.world.survival;
    let drop = match (s.cold, s.low_oxygen, s.avalanche.avalanche_drop) {
        (true, _, _) => OverlayDrop::Cold,
        (false, true, _) => OverlayDrop::LowOxygen,
        (false, false, true) => OverlayDrop::Avalanche,
        _ => OverlayDrop::Default,
    };
    // the presets the level's scripts can start and the drop's own, their states loaded up front
    let mut presets = match ride.world.survival.objectives.as_deref() {
        Some(d) => {
            let event = ride.session.event.setup.objectives.as_ref().map(|e| &e.scripts);
            ssx_physics::controllers::postfx_presets(d, event)
        }
        None => Vec::new(),
    };
    let drop_postfx = lighting.and_then(|l| l.postfx.clone());
    if let Some(name) = drop_postfx.as_ref().filter(|n| !presets.contains(n)) {
        presets.push(name.clone());
    }
    let goggles = ride.world.survival.goggles_preset.as_ref().map(|p| &p.state);
    let (layers, topogrid) = match ssx_assets::postfx::LevelPresets::load(big_root, &presets) {
        Ok(p) => {
            let layers = ssx_bevy_render::post::layers::load(&p);
            // the post-FX manager's service with the layer list and the presets' layers; the drop's start (0x82924EC0)
            // asks it for the drop's preset (the ge_drop's postfx text, field 0x5595A25C) at once and at full weight
            let scene = layers.scene();
            ride.session.postfx =
                ssx_assets::postfx_state::PostFxService::new(scene.layers.clone(), scene.layer_table());
            if let Some(name) = drop_postfx.as_deref()
                && ride.session.postfx.request(name, 0.0, 1.0).is_none()
            {
                warn!("post-FX: the drop's preset {name} names no layer (or did not load): the frame shows without it");
            }
            let topogrid = ssx_bevy_render::post::topogrid::load(big_root, layers.scene(), goggles);
            (Ok(layers), topogrid)
        }
        Err(e) => (Err(anyhow::anyhow!("{e:#}")), Err(e)),
    };
    let overlay = ssx_bevy_render::post::overlay::load(big_root, drop);
    let (layers, overlay, topogrid) = (Some(layers), Some(overlay), Some(topogrid));
    let avalanche = lighting.and_then(|l| crate::avalanche::load(big_root, l.disc_track()?, &ride));
    let noise = crate::camera::chase::load_noise(big_root);
    let ripple = ssx_physics::controllers::ripple::RippleTuning::load(big_root)
        .map_err(|e| warn!("landing ripple unavailable: {e:#}"))
        .ok();
    let visual = match &board {
        Some(_) => "board: common_board_geo (player_board.fx drawn with the object_default pass)",
        None => "board: placeholder box (board mesh unavailable)",
    };
    let body_label = match &body {
        Some(_) => "body: skinned character, player_body/hair/eye/apparel listing port (rim + fill, dynamicAOMult)",
        None => "body: placeholder capsule (character unavailable)",
    };
    let label = format!("{visual} | {body_label}");
    Ok(RideLoad {
        ride,
        board,
        body,
        fly,
        load_secs,
        spawn,
        layers,
        overlay,
        topogrid,
        avalanche,
        noise,
        ripple,
        label,
    })
}

/// Inserts a prepared ride: the state, the rider's entities, the screen effects, the avalanche, the camera's clips.
pub fn insert(world: &mut World, r: RideLoad) -> anyhow::Result<()> {
    match r.layers {
        Some(Ok(l)) => {
            let (line, warning) = ssx_bevy_render::post::layers::insert(world, l);
            info!("{line}");
            if let Some(w) = warning {
                warn!("{w}");
            }
        }
        Some(Err(e)) => warn!("post-FX layers unavailable: {e:#}"),
        None => {}
    }
    match r.overlay {
        Some(Ok(o)) => match ssx_bevy_render::post::overlay::insert(world, o) {
            Ok(line) => info!("{line}"),
            Err(e) => warn!("screen effects unavailable: {e:#}"),
        },
        Some(Err(e)) => warn!("screen effects unavailable: {e:#}"),
        None => {}
    }
    match r.topogrid {
        Some(Ok(t)) => match ssx_bevy_render::post::topogrid::insert(world, t) {
            Ok(line) => info!("{line}"),
            Err(e) => warn!("TOPOGRID unavailable: {e:#}"),
        },
        Some(Err(e)) => warn!("TOPOGRID unavailable: {e:#}"),
        None => {}
    }
    if let Some(scene) = r.avalanche {
        info!("{}", scene.summary());
        world.insert_resource(scene);
    }
    // the viewer's camera switches (the game has none: `ssx_bevy_core::world_bridge::ViewerCamera`)
    let viewer = world.get_resource::<ssx_bevy_core::world_bridge::ViewerCamera>().copied().unwrap_or_default();
    if let Some(mut noise) = r.noise {
        if viewer.noise_off {
            info!("chase camera: the normal camera's noise layers are off (SSX_CAMERA_NOISE=off)");
            noise.normal_layers = false;
        }
        world.insert_resource(noise);
    }
    world.insert_resource(GearHud::default());
    world.insert_resource(TerrainRipple { tuning: r.ripple, ..TerrainRipple::default() });
    // `SSX_RIDE_STRIP`: the grinds' frame strips and log (`grinds.md`)
    if let Some(s) = strip::GrindStrip::from_env() {
        world.insert_resource(s);
    }
    let (load_secs, spawn) = (r.load_secs, r.spawn);
    info!("Ride: physics world built in {load_secs:.2}s; spawn {:.1} heading {:.2}", spawn.0, spawn.1);
    let mut ride = r.ride;
    ride.viewer_camera_type = viewer.camera_type;
    // the renderer's copy of what it reads of the ride, from the ride's first frame ([`sync_render_state`])
    world.insert_resource(render_state(&ride));
    world.insert_resource(ride);
    world.insert_resource(RiderLabel(r.label));
    world.insert_resource(if r.fly { CameraMode::Fly } else { CameraMode::Chase });
    rider_visual::insert(world, r.board, r.body);
    Ok(())
}

/// Registers the ride's systems (they run while a [`Ride`] exists); `hud`: the debug lines.
pub fn register(app: &mut App, hud: bool) {
    let riding = resource_exists::<Ride>;
    ssx_bevy_core::level_scope::scoped::<key_player::TestPad>(app);
    ssx_bevy_core::level_scope::scoped::<tap_script::TapScript>(app);
    ssx_bevy_core::level_scope::scoped::<pad_script::PadScriptRun>(app);
    rumble::register(app);
    app.add_observer(controls::pad_axes_as_read);
    app.init_resource::<PausedFrames>()
        .init_resource::<crate::camera::spectator::Spectator>()
        .add_systems(
            Update,
            (crate::camera::spectator::focus, crate::camera::spectator::drive)
                .chain()
                .after(crate::camera::chase::follow)
                .run_if(riding),
        )
        .add_systems(FixedUpdate, fixed_step.in_set(RideStepSet).run_if(riding))
        .add_systems(FixedUpdate, tap_script::steps.after(RideStepSet).run_if(riding))
        .add_systems(FixedUpdate, (pad_script::check, ride_trace::write).after(RideStepSet).run_if(riding))
        .add_systems(
            PreUpdate,
            (
                key_player::test_pad.run_if(riding),
                tap_script::inject.run_if(riding),
                pad_script::send.run_if(riding),
                key_player::test_pad_end.run_if(not(riding)).run_if(resource_exists::<key_player::TestPad>),
            )
                .before(bevy::input::InputSystems),
        )
        .add_systems(
            Update,
            (
                frame_step.in_set(RideStepSet),
                place_rider,
                crate::avalanche::update,
                shade_rider,
                animate_rider,
                light_gear,
                terrain_ripple,
                screen_effects,
                crate::camera::chase::follow,
                report,
            )
                .chain()
                .run_if(riding),
        )
        .add_systems(RunFixedMainLoop, latch_frame.in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop).run_if(riding))
        .add_systems(Update, sim_clock::draw_with_ride.after(place_rider).run_if(riding))
        .add_systems(PostUpdate, latch_frame_end.run_if(riding))
        .add_systems(PostUpdate, sync_render_state.in_set(RideRenderSync).run_if(riding))
        .add_systems(Update, draw_rail_debug.after(place_rider).run_if(riding))
        .add_systems(Update, strip::capture.after(report).run_if(riding))
        .add_systems(Update, world_render.after(place_rider))
        .add_systems(ssx_bevy_core::level_scope::LevelStartup, spawn_outro_fade.run_if(riding))
        .add_systems(Update, outro_fade.after(place_rider).run_if(riding))
        .add_systems(Update, sim_id::look_vertex_rows.run_if(riding))
        .add_systems(ssx_bevy_core::level_scope::LevelStartup, snowballs::spawn.run_if(on_foot_ride))
        .add_systems(
            Update,
            (snowballs::place, snowballs::crosshair).chain().after(animate_rider).run_if(on_foot_ride),
        );
    sim_clock::register(app);
    crate::camera::chase::register(app);
    ssx_bevy_render::materials::snow::register(app);
    crate::avalanche::register(app);
    rider_visual::register(app);
    ssx_bevy_core::level_scope::scoped::<Ride>(app);
    ssx_bevy_core::level_scope::scoped::<RideRenderState>(app);
    ssx_bevy_core::level_scope::scoped::<GearHud>(app);
    ssx_bevy_core::level_scope::scoped::<TerrainRipple>(app);
    ssx_bevy_core::level_scope::scoped::<RiderLabel>(app);
    ssx_bevy_core::level_scope::scoped::<CameraMode>(app);
    ssx_bevy_core::level_scope::scoped::<strip::GrindStrip>(app);
    if hud {
        // the overlay (`shell::viewer_hud`) yields its corner to the ride's lines; H, the text's own key, shows it
        app.add_systems(ssx_bevy_core::level_scope::LevelStartup, spawn_hud.run_if(riding))
            .add_systems(
                Update,
                (update_hud.after(animate_rider), update_trick_hud.after(animate_rider)).run_if(riding),
            )
            .add_systems(ssx_bevy_core::level_scope::LevelPostStartup, hide_viewer_hud.run_if(riding))
            .add_systems(Update, toggle_viewer_hud.run_if(riding));
    }
}

/// What the renderer reads of the ride (its crate is below this one): the run, the render clock, the drawn frame's
/// caster contact, the streaming position while the streamer provides it.
fn render_state(ride: &Ride) -> RideRenderState {
    RideRenderState {
        run: ride.run(),
        render_time: ride.render_time,
        contact: ride.render.contact,
        stream_from_start: ride.stream_from_start(),
    }
}

/// The renderer's copy of the ride's values each frame, in `PostUpdate` ([`RideRenderSync`]): after the steps, the
/// drawn frame and a restart, which change them (all in `Update` and before); the renderer's readers run after it.
fn sync_render_state(ride: Res<Ride>, state: Option<ResMut<RideRenderState>>) {
    if let Some(mut state) = state {
        state.set_if_neq(render_state(&ride));
    }
}

/// A ride under `rider.onFoot` (the snowballs' systems run only then).
fn on_foot_ride(ride: Option<Res<Ride>>) -> bool {
    ride.is_some_and(|r| r.world().switches.on_foot)
}

impl Ride {
    /// What the audio reads of the ride this frame (its crate is below this one: the shell's systems hand it over).
    pub fn audio_view(&self) -> ssx_bevy_audio::RideAudioView<'_> {
        ssx_bevy_audio::RideAudioView {
            steps: self.steps,
            state: &self.state,
            session: &self.session,
            world: self.world(),
            heli: self.heli.as_ref(),
            last_exec: self.last_exec.as_ref(),
            intro: self.intro.as_ref(),
            audio_tags: &self.audio_tag_log,
            hold: self.hold,
            paused: self.paused,
            rewinding: self.rewinding,
            rewind_backwards: self.rewind_backwards,
        }
    }
}
