//! One execution of the player's scene-op list with what surrounds the rider's step (`Docs/research/riding-logic.md`
//! §12.3, §14.1, §18): one game frame (`FSGameSimulationBE_Step` 0x823D2DF0, §18.5) — its first modules (the HUD
//! message, the trigger system, the objectives and controllers, the ghost feed: [`Session::begin_frame`]), then its
//! simulation phase (the rewind manager and playback, the step, the recorder, the score manager with the event and the
//! death timer: [`Session::simulate_with`]).

use crate::death::{DeathState, DeathTimer, DeathTimerEvent, GameFlowFlags, RiderDead};
use crate::event::{EventInputs, EventManager, EventUpdate};
use crate::graph::RiderGraph;
use crate::rewind::{LiveRewindRule, RecordFlags, RewindBuffer, RewindManager, RewindPad, RewindStep, RewindTuning};
use crate::rider::{Input, RiderState, StepContext, TrickInput, World, scoring_context, step_with_trigger};
use crate::triggers::TriggerTracker;
use crate::{DT_TICKS, TICKS_PER_SECOND};

pub mod bots;
pub mod camera;
pub mod dilation;
pub mod geotags;

/// The game loop's fixed delta (s; `LoopSimulation`'s 30 Hz, constructor 0x8236F188), the step the frame's modules run
/// on (0x823D2E4C: its +0x84, [`loop_step`] of this delta), which the time dilation does not scale; the score manager
/// reads `FLT_SimDeltaTime` (0xCE) instead.
pub const LOOP_STEP_S: f32 = DT_TICKS / TICKS_PER_SECOND;

/// `LoopSimulation`'s time-scale factor +0xD8 (its stage's +0x28): the constructor's 1.0 (`0x8236F234`). Its one
/// writer, the listener 0x8236F160 of message 0x01FC1E38 (`0x8236F180 stfs f0,0xD8(r11)`), has no sender in the image
/// (the id occurs only at the handler's test and its three registrations, 0x8236F204 / 0x8236F2B0 / 0x8236F934), and
/// the setter 0x8236EB50 has no caller.
pub const LOOP_TIME_SCALE: f32 = 1.0;

/// 0x8236EA70, the slot +0x18 of `LoopSimulation`'s stage (vtable 0x82007988, called by the stage step 0x82895AA8 at
/// `0x82895B74`): the step +0x84 (`stage-0x2C`) from the loop's delta — the delta unscaled while the pause manager
/// (`[0x838AB8F0]`) holds (its paused byte +0x1E set) without reason 2 active (0x82373AC0: its byte +0x1F + 2), else
/// (no pause manager, not paused, or reason 2 active: `0x8236EAC4`…`0x8236EACC`) the delta times the factor +0xD8.
pub fn loop_step(held_without_reason_2: bool) -> f32 {
    if held_without_reason_2 { LOOP_STEP_S } else { LOOP_STEP_S * LOOP_TIME_SCALE }
}
pub mod heli_jump;
mod player_values;
pub mod read_ahead;
pub mod recorder;
pub mod results_job;
pub mod survive;
pub mod tombstones;
pub mod tutorial;

mod execute;
mod scripts;

pub use player_values::{REWIND_ENABLED, TRACK_END_REACTION, player_state_value};
pub use scripts::{ScriptsBuild, ScriptsInputs};

/// The session state around the rider: rewind, dilation, the trigger pairs, the death timer, the game flow.
#[derive(Clone, Debug)]
pub struct Session {
    pub buffer: RewindBuffer,
    pub manager: RewindManager,
    /// `FLT_TimeDilation` of the next execution ([`dilation`]).
    pub dilation: f32,
    /// `GameLoopSceneOp`'s dilation state for the next execution.
    pub time_dilation: dilation::TimeDilation,
    /// The op's game states as the last execution left them (op 6's, or the playback's restore of the shown
    /// snapshot's): what the frame's audio reads and the record keeps.
    pub executed_dilation: dilation::DilationGameState,
    pub tracker: TriggerTracker,
    pub timer: DeathTimer,
    pub flow: GameFlowFlags,
    /// The event is over: the death timer ran out (0x824CE208) or the results were posted.
    pub event_ended: bool,
    /// The front end's results object in the FE meta manager's job list ([`results_job`]): queued by the results,
    /// advanced by each frame's job pass, `Results_Process` two passes after the results' execution.
    pub results_job: results_job::ResultsJob,
    /// The Live bit the results request reads (0x824ACBD8 of the results' user, 0x8251DA90's op): the shell sets it
    /// while the port's RiderNet session is held; the request then waits for the online op ([`results_job`]).
    pub results_live: bool,
    /// The game mode's results handlers make the front end's results object ([`results_job`]): the results 0xD157D318
    /// → 0x82399C80 call the current game mode's vt+0x18 and the failed results 0x8E48348C → 0x82396070 its vt+0x20
    /// (through 0x823833A8). The other modes' slots make the object: `FUN_8247D860`'s callers are 0x82482058 (vtable
    /// word 0x82024720; called by 0x824AA058 and 0x824BE6F8), 0x82481B78 (words 0x82024728, 0x82028818, 0x8202CFA0)
    /// and 0x82383AB8. In game mode 3 (the Global Events) the slots are the live event manager's 0x8242EB80 /
    /// 0x8242EE98, which call no `FUN_8247D860`: no object, no results request, no `Results_Process`. The shell sets it
    /// from the front end's game mode; a restart is the same level and keeps it.
    pub results_object: bool,
    /// The player's `IRaceInterface` word +0x18 (vt+0x58 0x82ACDB00 reads it): 0 from the interface's constructor
    /// (0x82ACDC1C), written only by its vt+0x54 0x82ACDAF8, which the score manager's loop restart 0x824C9F78 calls
    /// with its loop count +0x1D8 (0x824CA048…0x824CA05C, on its +0x80, the player's interface `ScoreManager_Init`
    /// 0x824CE7DC stores). The interface's reset vt+8 (0x82ACD998) leaves it, so it is the count as of the last loop
    /// restart: one behind +0x1D8 between a loop's count (state 4 → 5) and its restart. A restart's new player
    /// actor has a new interface ([`Session::reset`]). The live event manager's XP reads it (0x8242DE60).
    pub racer_loops: u32,
    /// The physics manager's pad latch (+0x12E, ctor 0x82AB5BF0, messages 0x82AB5B00): set by the finish 0x1CC8ED4D
    /// and the results 0xD157D318 / 0x8E48348C, cleared by the survive loop's 0x78669743; while set the manager's step
    /// (0x82AB0DA0) zeroes the pads (`riding-logic.md` §18.4).
    pub pads_released: bool,
    /// 3.02's pad hold of a head-to-head heat, the physics manager's +0x12F: set by the heat's set-up message 0x1F9AD76C
    /// (TU2 0x82A80D0C; its one sender TU2 0x82400448), cleared by the countdown's end 0x4669B0A4 (TU2 0x82A80D20); 0
    /// from the manager's constructor (TU2 0x82A864C0). Never set without the update ([`Self::hold_for_heat`]).
    pub heat_hold: bool,
    /// +0x130: the countdown's end 0x4669B0A4 sets it (TU2 0x82A80D24), `MsgTriggerRaceStart` 0x2E3AFE29 clears it
    /// (TU2 0x82A80D34); 0 from the constructor (TU2 0x82A864C8). While it or [`Self::heat_hold`] holds, the step
    /// (TU2 0x82A81088) reads four zeroed records of its own (0x838DE708, zeroed each step at TU2 0x82A811A4), and with
    /// +0x130 first sets their floats +0x8 and +0x3C to 1.0 (TU2 0x82A81208…0x82A8122C): the stick pushed forward,
    /// which takes the ready loop to the GO (`BLN_Pad_GetGoing`).
    pub heat_go: bool,
    /// The score manager's event flow (the drop's event, its course and rivals: [`EventManager::new`]).
    pub event: EventManager,
    /// UI value 0x125: `INT_RewindCountCurrent` as the score manager's last update copied it (0x824C8DB0); the rewind
    /// hint needs it above 0.
    pub ui_rewind_count: i32,
    /// The rider's particle feature ([`crate::avalanche`]; not in the rewind snapshot).
    pub avalanche: crate::avalanche::AvalancheSim,
    /// A survive-to-death event's loop ([`survive`]); `None` otherwise.
    pub survive: Option<survive::SurviveLoop>,
    /// A `RaceBots` / `TrickBots` event's bots ([`bots::BotRace`]); `None` otherwise.
    pub bots: Option<bots::BotRace>,
    /// The ghost manager's latches ([`bots::GhostLatches`]): the HUD's ghost list and the racers' ready-loop gate.
    pub ghost_manager: bots::GhostLatches,
    /// The ghost recorder ([`recorder::GhostRecorder`]): the player's run, sampled on the ghost clock.
    pub recorder: recorder::GhostRecorder,
    /// UI 0xFC: the ghost clock +0x16C in ms as the score manager last wrote it (0x824CEB24; not while +0x1DC holds),
    /// the ghost feed's clock (`FUN_824BBAE8`).
    pub ui_ghost_clock_ms: u32,
    /// A heli-jump drop's finish ([`heli_jump`]; run by the caller after its helicopter's step).
    pub heli_jump: Option<heli_jump::HeliJump>,
    /// The tutorial manager the objectives drive ([`tutorial::Tutorial`]); every level has one.
    pub tutorial: Option<tutorial::Tutorial>,
    /// The skyboard tutorial's end NIS ([`read_ahead::SequenceNis`]): read when the objectives build its `DO_PlayNis`.
    pub sequence_nis: Option<read_ahead::SequenceNis>,
    /// The NIS scenes' `script_posted_events` tags ([`crate::nis_events`]).
    pub nis_events: crate::nis_events::NisEvents,
    /// The game start's batches and the level's scene batch as data ([`crate::objectives::LevelScripts`]).
    pub scripts: Option<std::sync::Arc<crate::objectives::LevelScripts>>,
    /// The drop's disc geotags ([`geotags::GeotagRun`]); run after the trigger system.
    pub geotags: Option<geotags::GeotagRun>,
    /// A survive event's tombstones ([`tombstones::Tombstones`]); `None` without them.
    pub tombstones: Option<tombstones::Tombstones>,
    /// The level's objectives: built at the first execution, updated in each frame's first modules.
    pub objectives: Option<crate::objectives::LevelObjectives>,
    /// The world entities' controllers ([`crate::controllers::Controllers`]), updated right after the objectives.
    pub controllers: Option<crate::controllers::Controllers>,
    /// Keep the controllers' log ([`crate::controllers::Controllers::log`]; tools).
    pub controllers_log: bool,
    /// Where the rider's step runs its side work ([`crate::workers`]); in line without.
    pub workers: Option<std::sync::Arc<dyn crate::workers::Workers>>,
    /// Named scene entities with a controller the caller supplies (`DropHeli`), added at the controllers' load.
    pub named_entities: Vec<crate::controllers::NamedEntity>,
    /// Named flags forced after every objectives update (a tool's setup, `ride_sim --cold` / `--low-oxygen`).
    pub flag_overrides: Vec<(String, bool)>,
    /// The level batch was built (or there was none to build).
    pub objectives_loaded: bool,
    /// The level's first build of its scripts made ahead ([`ScriptsBuild::ahead`]): the first execution takes it when
    /// it was made from the execution's world, the session's inputs and the content state as they are then
    /// ([`ScriptsBuild::made_from`]).
    pub scripts_ahead: Option<ScriptsBuild>,
    /// The first execution took [`Self::scripts_ahead`].
    pub scripts_built_ahead: bool,
    /// Keep the objective runner's log ([`ssx_lua::game::objectives::Runner::log`]; tools).
    pub objectives_log: bool,
    /// The screen fade the objectives drive (`DO_FadeOut` / `DO_FadeIn`; the outros, [`crate::outro::ScreenFade`]).
    pub screen: crate::outro::ScreenFade,
    /// The stats store ([`crate::stats`]); its persistent scope empty unless the caller loads the profile's.
    pub stats: crate::stats::StatsStore,
    /// The score manager's copy of the last trick record (+0x280, `MsgScoreTrickUpdate`) the stats read.
    pub stats_record: crate::scoring::TrickRecord,
    /// `BLN_BackwardsPortionOfRewind` of the last execution (playback at speed ≤ 2⁻¹⁶).
    pub rewind_backwards: bool,
    /// The profile's permanent named flags by hash ([`Session::seed_named_flags`]), seeding the flag store.
    pub named_flag_seed: std::collections::BTreeSet<u32>,
    /// UI values the objectives read as flags (`HUD_Ready` 0x124, `HUD_RaceStarted` 0x121; [`Session::set_ui_flag`]).
    pub ui_flags: std::collections::BTreeMap<u16, bool>,
    /// The next frame is the level's first (or a restart's): the activation's dt-0 step before its first modules.
    pub first_frame: bool,
    /// The frame's first modules ran ([`Self::begin_frame`]) and its simulation phase has not.
    pub frame: Option<FrameHead>,
    /// The last execution's `MsgTriggerRaceStart` and ticks, which the next frame's ghost feed reads.
    pub last_race_start: bool,
    pub last_dt: f32,
    /// The racers' "Touch" in a volume named `end` as the frame's trigger update saw them.
    pub racer_end: [bool; crate::event::MAX_RACERS],
    /// The objectives' effects of this execution are not yet cleared ([`Self::update_objectives`]).
    pub effects_fresh: bool,
    pub effects_from: usize,
    /// The `DO_AudioPostEvent`s of this execution's objectives and controllers updates, in their order (the action
    /// 0x824DC1D0 calls the entity's audio interface 0xD19DDE70 at once): what the entities' audio components receive.
    pub audio_posts: Vec<AudioPost>,
    /// The scripting updates of this execution (`FMGameScripting` 0x82379D40: the objectives, then the entity manager
    /// with the boarder audio component's `BoarderAudio_Update`): one, the level's first execution two.
    pub scripting_updates: u32,
    /// The last execution's `FLT_SimDeltaTime` (s): what a paused frame's score manager reads ([`Self::paused_frame`]).
    pub last_sim_dt_s: f32,
    /// The loop's step +0x84 of this frame (s, [`loop_step`]): what the frame's first modules and a paused frame's run
    /// on; the host sets it from the pause manager before the frame ([`Self::set_loop_step`]).
    pub loop_step_s: f32,
    /// The drop helicopter's last physics query (scene op 26, [`Self::heli_physics_queries`]).
    pub downwash: Option<crate::helicopter::downwash::Downwash>,
    /// The audio's presentation type (`DO_AudioSetPresentationType` 0x823E9270 → 0x824DB3C0 → 0x8250EF30: the race
    /// flow's +0x38 → state message 0x992B13E8 +0x14, the game info's +0x298): 1 `TutorialSkydrop`, 2 `TutorialGround`.
    /// The flow sets 3 when it is built (0x8250EBF0) and 0 at the loading screen (event 0x33, 0x825111F0); its readers
    /// (`ssx_audio::sfx::presentation`) test only 1 and 2, so the level starts with 0 and a restart keeps it.
    pub presentation: i32,
    /// The post-FX manager's service (interface 0xC8444637): the layers the objectives' `DO_PostFXStart` and the
    /// controllers' post-FX tracks start, which the renderer blends. The caller gives it the level's presets' layers
    /// and starts the drop's preset (the drop's start 0x82924EC0); a restart keeps it.
    pub postfx: ssx_assets::postfx_state::PostFxService,
    /// The camera actor's state beside its graphs (`TheCamera`'s script values, `INT_CameraType`'s writes, the
    /// random value the camera's target query relays; [`camera::CameraActor`]).
    pub camera: camera::CameraActor,
}

/// A `DO_AudioPostEvent(entity, event, parameter)` (0x824DC1D0: the entity's audio component +0x14 with the event's
/// and the parameter's names).
#[derive(Clone, Debug)]
pub struct AudioPost {
    pub entity: crate::objectives::Name,
    pub event: crate::objectives::Name,
    pub parameter: crate::objectives::Name,
    /// The scripting update of the execution that posted it (0 the first, [`Session::scripting_updates`]).
    pub update: u32,
    /// The player's trajectory point when it was posted (what the player's boarder component sends with it: the
    /// entity's transform, vt+0x14).
    pub rider_position: glam::Vec3,
}

/// `rewinds.history`'s rings reserved before a ride: the rewind buffer's ([`RewindBuffer::with_snapshots`]) and the
/// camera actor's beside it ([`camera::CameraActor::reserve_ring`]), made before the ride's sim content id so a refusal
/// is known there (`ssx_assets::career::switches::reserve_history`), and handed to
/// [`Session::apply_rewind_switches`], which allocates neither again.
pub struct RewindRings {
    buffer: RewindBuffer,
    camera: camera::CameraRing,
}

impl RewindRings {
    /// The rings of `snapshots` slots (at least the game's 450), each allocated once here; refused when the memory is
    /// not there.
    pub fn reserve(snapshots: usize) -> std::result::Result<Self, std::collections::TryReserveError> {
        let buffer = RewindBuffer::with_snapshots(snapshots)?;
        let camera = camera::CameraActor::reserve_ring(buffer.snapshots())?;
        Ok(Self { buffer, camera })
    }

    /// The rings' slots.
    pub fn snapshots(&self) -> usize {
        self.buffer.snapshots()
    }
}

/// What one [`Session::execute`] did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Execution {
    pub rewind: RewindStep,
    /// This execution's ticks (`DT_TICKS × FLT_TimeDilation`).
    pub dt: f32,
    /// `BLN_IsAlive` when the execution started (what `PlayerUpdate` read).
    pub was_alive: bool,
    /// `MsgRiderDead` sent this execution (to the score manager; a running timer ignores it).
    pub rider_dead: Option<RiderDead>,
    /// `MsgRiderLand` sent this execution ([`crate::rider::StepEvents::rider_land`]; a playback sends none).
    pub rider_land: Option<f32>,
    /// The score manager's death timer this execution.
    pub timer: DeathTimerEvent,
    /// The rewind snapshot slot `RewindRecordSceneOp` wrote this execution (`None` while nothing is recorded).
    pub recorded: Option<usize>,
    /// The slot the rewind's playback showed this execution, whose rider block the record op's playback branch copies
    /// (0x82CF2B28; [`crate::rewind::RewindBuffer::played_slot`]).
    pub played: Option<usize>,
    /// The rewind ring's slots ([`RewindBuffer::snapshots`]: the game's 450, or `rewinds.history`'s): the rings of the
    /// record's other parts — the camera actor's, the rider graph's, the chase camera's — are as long.
    pub snapshots: usize,
    /// `MsgTriggerRaceStart` was sent (the event started) and what the score manager's update did.
    pub race_start: bool,
    pub event: EventUpdate,
    /// What the survive-to-death loop did in this frame's first modules ([`FrameHead::survive`]).
    pub survive: survive::SurviveStep,
}

/// The pads an execution's step reads (the physics manager's step 0x82AB0DA0 reads them before the scene ops): the
/// controls, the trick buttons, the boost trigger's travel (R2) and the rewind pad; the default is every pad released.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pads {
    pub input: Input,
    pub tricks: TrickInput,
    pub r2: f32,
    pub rewind: RewindPad,
}

/// What a frame's first modules did ([`Session::begin_frame`]): the rider the objectives replaced, which the frame's
/// step steps — its graph's NIS and the helicopter are the caller's to set before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameHead {
    /// The survive-to-death loop bound the heli pickup's outro or looped to the top ([`survive::SurviveStep`]).
    pub survive: survive::SurviveStep,
    /// A heli-jump drop's finish ([`heli_jump::HeliJump::apply_objectives`]); `heli_jump_error` when its outro could
    /// not be read.
    pub heli_jump: heli_jump::HeliJumpUpdate,
    pub heli_jump_error: Option<String>,
}

impl Session {
    /// 3.02's message 0x1F9AD76C (the heat's set-up, TU2 0x82400398): the pad hold +0x12F set (TU2 0x82A80D0C).
    pub fn hold_for_heat(&mut self) {
        self.heat_hold = true;
    }

    /// 3.02's message 0x4669B0A4 (the countdown's end with the local player competing, TU2 0x824019E0): +0x12F cleared,
    /// +0x130 set (TU2 0x82A80D20 / 0x82A80D24) until the race start.
    pub fn release_heat_hold(&mut self) {
        (self.heat_hold, self.heat_go) = (false, true);
    }

    /// The pads the physics manager's step hands on: 3.02's heat records while either heat flag holds (zeroed, the
    /// left stick's y 1.0 with +0x130: the record's +0x3C is word 4 of the 0x64 bytes from +0x38 the base step
    /// TU2 0x83528B88 copies for the input devices, the stick's y; +0x8 lies before them and the base step reads nothing
    /// else of the records), else zeroed while the disc's latch +0x12E holds (0x82AB0DA0), else the pads.
    pub fn stepped_pads(&self, pads: Pads) -> Pads {
        if self.heat_hold || self.heat_go {
            let tuck = if self.heat_go { 1.0 } else { 0.0 };
            Pads { input: Input { tuck, ..Input::default() }, ..Pads::default() }
        } else if self.pads_released {
            Pads::default()
        } else {
            pads
        }
    }

    /// Whether the step's pads are not the player's ([`Self::stepped_pads`]): their buttons are all up.
    pub fn pads_replaced(&self) -> bool {
        self.pads_released || self.heat_hold || self.heat_go
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new(RewindTuning::default())
    }
}

impl Session {
    /// A session at the event start (the rewinds left set at its first execution, the timer idle).
    pub fn new(tuning: RewindTuning) -> Self {
        Session {
            buffer: RewindBuffer::new(),
            manager: RewindManager::new(tuning),
            dilation: 1.0,
            time_dilation: dilation::TimeDilation::default(),
            executed_dilation: dilation::DilationGameState::default(),
            tracker: TriggerTracker::default(),
            timer: DeathTimer::default(),
            flow: GameFlowFlags::default(),
            event_ended: false,
            results_job: results_job::ResultsJob::Idle,
            results_live: false,
            results_object: true,
            racer_loops: 0,
            pads_released: false,
            heat_hold: false,
            heat_go: false,
            event: EventManager::default(),
            ui_rewind_count: 0,
            avalanche: crate::avalanche::AvalancheSim::default(),
            survive: None,
            bots: None,
            ghost_manager: bots::GhostLatches::default(),
            recorder: recorder::GhostRecorder::default(),
            ui_ghost_clock_ms: 0,
            heli_jump: None,
            tutorial: None,
            sequence_nis: None,
            nis_events: crate::nis_events::NisEvents::default(),
            scripts: None,
            geotags: None,
            tombstones: None,
            objectives: None,
            controllers: None,
            controllers_log: false,
            workers: None,
            named_entities: Vec::new(),
            flag_overrides: Vec::new(),
            objectives_loaded: false,
            scripts_ahead: None,
            scripts_built_ahead: false,
            objectives_log: false,
            screen: crate::outro::ScreenFade::default(),
            rewind_backwards: false,
            ui_flags: std::collections::BTreeMap::new(),
            named_flag_seed: Default::default(),
            stats: crate::stats::StatsStore::default(),
            stats_record: Default::default(),
            first_frame: true,
            frame: None,
            last_race_start: false,
            last_dt: DT_TICKS,
            racer_end: [false; crate::event::MAX_RACERS],
            effects_fresh: true,
            effects_from: 0,
            audio_posts: Vec::new(),
            scripting_updates: 0,
            last_sim_dt_s: 0.0,
            loop_step_s: LOOP_STEP_S,
            downwash: None,
            presentation: 0,
            postfx: ssx_assets::postfx_state::PostFxService::default(),
            camera: camera::CameraActor::built(),
        }
    }

    /// A heli-jump drop's contact query (`QueryTask_Player_NearHeliGrabHandle`, the interaction toolkit's ops 29 / 30
    /// after the helicopter's ops 13 / 19 / 26): after the execution, on its helicopter and the rider graph's active
    /// `nodes`; the next frame's objectives read the contact ([`Self::begin_frame`]).
    pub fn heli_contact_query(
        &mut self,
        s: &crate::rider::RiderState,
        heli: Option<&crate::helicopter::Helicopter>,
        nodes: Option<&[String]>,
    ) {
        if let Some(h) = self.heli_jump.as_mut() {
            h.contact_query(s, heli, nodes);
        }
    }

    /// The last execution's `BLN_IsTimeDilating` (0x82CFF9F0), `INT_TimeDilationState` == 1 and `FLT_TimeDilation`
    /// ([`Self::executed_dilation`]).
    pub fn executed_time_dilation(&self) -> (bool, bool, f32) {
        let g = self.executed_dilation;
        (g.is_dilating(), g.op.state == dilation::DilationState::HeliTrick, g.factor)
    }

    /// The game's restart ("Restart the drop", a respawn): a new rewind node (empty buffer, no session, the rewinds left
    /// initialised again at the next execution: [`RewindManager::restart`]), normal time, no pairs, the timer idle.
    /// `old` is the run before's rider, on `w`: the world entities' controllers exit on it.
    pub fn reset(&mut self, old: &mut RiderState, w: &World) {
        // The restart's notification first (`doRestart` 0x825F2570 → the front end's +0x3C 0x824047E0 → the level
        // message 0xB0E2239A with payload 2, sent before the frame-state request): `FMGameScripting`'s handler
        // 0x823772A8 resets the event service (0x823D65B8): both lists emptied, the race flags cleared — a finished
        // run's `RaceEnded` with them (`lua.md` §3.10).
        // Then the way into `FSGameSimulationLoading` shuts `FMGameEntity` down: the level's objectives (set B
        // destroyed, the temporary flags cleared), then the world entities (0x823FFCC0); the way back loads them again.
        if let Some(o) = self.objectives.as_mut() {
            o.runner.events.reset();
            o.shut_down_level();
        }
        // the same message's case 2 in the FE meta manager's handler (0x82390E70 → 0x82440B10 at 0x82390F64): the
        // geotag manager's placing reset
        if let Some(g) = self.geotags.as_mut() {
            g.restart();
        }
        self.restart_controllers(old, w);
        if let Some(o) = self.objectives.as_mut() {
            o.load_level_again();
        }
        // `MsgRestart`'s handler 0x8238D2B8 and the restart's level message (0x82390E70 case 2) ask the HUD message
        // component for state 7 with no time (`HudMessage_Request` 0x82585068 at 0x8238D320 and 0x82390FB8): a
        // message still up from the run before (with seconds left) does not keep the restarted objective's back.
        if let Some(t) = self.tutorial.as_mut() {
            t.message.request(tutorial::HudMessage::READY, 0.0);
        }
        self.manager.restart(&mut self.buffer);
        // the ghost recorder's `GMPY` source is the new node's block
        self.recorder.rewind_node_rebuilt();
        (self.dilation, self.time_dilation) = (1.0, dilation::TimeDilation::default());
        self.tracker = TriggerTracker::default();
        self.timer = DeathTimer::default();
        self.event_ended = false;
        // the run's results object: the game's restarts (the post-race menu, the pause menu) come frames after the
        // results' two passes, which paused frames run too; the next run's results make a new one
        self.results_job = results_job::ResultsJob::Idle;
        // the new player actor's race interface (its constructor's +0x18, 0x82ACDC1C)
        self.racer_loops = 0;
        // A restart makes a new physics manager (ctor 0x82AB5BF0 clears the pad latch; the frame state 6 round trip,
        // 0x82896E28 / 0x823FEB90; `riding-logic.md` §18.4).
        self.pads_released = false;
        // (3.02's constructor clears the heat's two flags beside it, TU2 0x82A864C0 / 0x82A864C8)
        (self.heat_hold, self.heat_go) = (false, false);
        // The new manager's world: the entities' bodies frozen at their placements again (`crate::rigid`).
        if let Some(c) = self.controllers.as_mut() {
            c.reset_bodies();
        }
        // The restart's new player actor has a new game-state block (`BLN_PlayerHeliContact` below): a delayed finish's
        // cleared `BLN_RewindEnabled` (the score manager's write into the old block, `crate::event`) is gone with it —
        // the new node's count has the block's defaults (`RewindManager::restart`), and the score manager's reset
        // drops the value it saved.
        self.event.reset();
        self.forget_player_values();
        self.flow.track_finished = false;
        self.avalanche.warp();
        if let Some(b) = self.bots.as_mut() {
            b.reset();
        }
        self.ghost_manager = bots::GhostLatches::default();
        // the ghost recorder's handler of the restart (0x824BB828 → `GhostManager_OnRestart` 0x824B5B90); a save still
        // waiting was taken before, at the ghosts module's shutdown (the caller's, `recorder::GhostRecorder::halted`)
        self.recorder.on_restart();
        if let Some(t) = self.tombstones.as_mut() {
            t.reset();
        }
        // The new manager's camera actor (`camera::CameraActor::rebuild`): its game state at the defaults, its random
        // value seeded from the global generator again.
        self.camera.rebuild();
        // The restart's first frame runs the activation's dt-0 step before its first modules, as the level's first
        // does; a head that ran before the restart is the run before's.
        (self.first_frame, self.frame, self.racer_end) = (true, None, [false; crate::event::MAX_RACERS]);
        (self.last_race_start, self.last_dt) = (false, DT_TICKS);
        self.downwash = None;
        // The heli jump as the survive loop's restart leaves it: the new manager's player actor has a new game-state
        // block (`BLN_PlayerHeliContact` false; `wingsuit.md` §2.1, the restart's new player actor) and the objectives
        // start from their first nodes (the grab's `DO_PlayNis` not run, `EndLevelJumpToHeliAss` not written).
        if let Some(h) = self.heli_jump.as_mut() {
            h.restart();
        }
    }

    /// The loop stage's step choice before the frame (0x8236EA70, [`loop_step`]).
    pub fn set_loop_step(&mut self, held_without_reason_2: bool) {
        self.loop_step_s = loop_step(held_without_reason_2);
    }

    /// The game's pause begin (0x823D2590): the score manager's +0x1DC set (0x823D25C8); no execution runs paused.
    pub fn pause_begin(&mut self) {
        self.event.waiting = true;
        // the ghost manager's pause (0x823D25D8 → 0x824BB8A0 with 1)
        self.recorder.pause(true);
    }

    /// The pause's end (0x823D2D40): +0x1DC cleared (0x823D2D80), also when the survive loop's wait had set it.
    pub fn pause_end(&mut self) {
        self.event.waiting = false;
        // (0x823D2D90 → 0x824BB8A0 with 0)
        self.recorder.pause(false);
    }

    /// One paused frame: no physics step, but `ScoreManager_Update` 0x824CE910 on the last `FLT_SimDeltaTime`
    /// (0x823D18B8, 0x823D1AD0): state 1 holds, a delayed finish counts down (0x824CEAB4) and the after-finish part
    /// (0x824CBDB0) runs — results posted in the pause.
    pub fn paused_frame(&mut self, s: &mut RiderState, w: &World) -> EventUpdate {
        let rewinding = self.rewind_backwards;
        // The frame's managers run paused too: `FSGameSimulationBE_Step` 0x823D2DF0 has no pause test on its way to
        // 0x823D3090 → `FMMetaManager_Update` 0x82399330 → its job pass ([`Self::job_pass`]), then `HudMessage_Update`
        // 0x82585A90 (at 0x82399514), on the loop's step (`LoopSimulation` +0x84): a message's seconds run out under a
        // popup or the pause menu, the results' request goes on.
        self.job_pass();
        if let Some(t) = self.tutorial.as_mut() {
            t.update(self.loop_step_s);
        }
        // the simulation phase runs the ghost recorder's sampler in a pause too (0x823D1A98); no scene step, so the
        // rewind node keeps its last block
        self.recorder.sample(s.traj, s.score.score);
        // and the racers manager's update after it (0x824B52B0 → `FUN_82502958`): fades and activations go on
        // paused the same straight line of `FUN_823D18B8`: the racers (0x823D1A98) read the clocks before the score
        // manager (0x823D1AD0, [`Self::score_manager`] below)
        if let Some(b) = self.bots.as_mut() {
            // the spawner's distances from the player's entity (0x824B5380 → GC+0x1D8 vt+0x14)
            if let Some(sp) = b.spawner.as_mut() {
                sp.set_reference(s.traj);
            }
            b.update_racers(bots::FADE_STEP_S, &self.event.racers);
        }
        self.recorder.after_execution(None);
        self.score_manager(s, w, self.last_sim_dt_s, (rewinding, None), true)
    }

    /// The FE meta manager's job pass (`FMMetaManager_Update` 0x82399330 → 0x8241B960 on its +0xF7C, before
    /// `HudMessage_Update`; every frame, paused or not): the results object's update ([`results_job`]) on the stats
    /// as they stand.
    fn job_pass(&mut self) {
        self.results_job.pass(&self.stats, self.results_live);
    }

    /// The live racers (a network session's other riders, [`bots::live`]) at this client's network tick `now`, before
    /// an execution: their roots for the score manager and the racer slots for the nearest to the player; a slot whose
    /// occupant changed starts its racer progress over.
    pub fn update_live_racers(&mut self, now: f64, player: glam::Vec3) {
        let Some(b) = self.bots.as_mut() else { return };
        for k in b.update_live(now, player) {
            if let Some(r) = self.event.racers.get_mut(k) {
                *r = crate::event::RacerProgress::default();
            }
            self.racer_end[k] = false;
        }
    }

    /// `BLN_RewindActive`: the playback runs.
    pub fn rewinding(&self) -> bool {
        self.buffer.is_active()
    }

    /// A single-player package's rewind switches (`ssx_assets::career::switches`, fixed at the ride's start and kept
    /// through its restarts): `rewinds.unlimited` as the live rule ([`LiveRewindRule::Unlimited`]),
    /// `rewinds.heldSpeed` ([`RewindManager::held_speed`]) and `rewinds.history`'s rings: `rings`, reserved for these
    /// switches before the ride's sim content id (the game's shell), taken as they are; without them reserved here
    /// ([`RewindRings::reserve`]), where a ring whose memory is not there is refused (the error; the session keeps the
    /// game's ring). The game's switches leave the session as it is.
    pub fn apply_rewind_switches(
        &mut self,
        sw: &ssx_assets::career::switches::RuleSwitches,
        rings: Option<RewindRings>,
    ) -> std::result::Result<(), std::collections::TryReserveError> {
        if sw.unlimited_rewinds {
            self.manager.set_live_rule(LiveRewindRule::Unlimited);
        }
        self.manager.held_speed = sw.rewind_held_speed.get();
        let n = sw.rewind_snapshots();
        if n != self.buffer.snapshots() {
            // the rings the game's shell reserved before the ride's sim content id, else reserved here (`ride_sim`)
            let rings = match rings.filter(|r| r.snapshots() == n) {
                Some(r) => r,
                None => RewindRings::reserve(n)?,
            };
            self.buffer = rings.buffer;
            self.camera.take_ring(rings.camera);
        }
        Ok(())
    }

    /// The rewind record node's block after execution `e` (`RewindRecordSceneOp_Execute` 0x82CF27E0, the node's
    /// +0x70), handed to the ghost recorder ([`recorder::GhostRecorder::after_execution`]): a recorded execution's,
    /// which `pack` packs from the rider after it (`RewindEntity_RecordRiderFxBlock` 0x82C75538) and its snapshot keeps;
    /// a playback's the shown snapshot's ([`RewindBuffer::played_rider_block`]: reversed while it runs backwards);
    /// otherwise (the janked latch) the node's last. `pack` runs only for a recorded execution; its `Err` leaves the
    /// block unknown, as does a playback of a snapshot whose block was never packed, and a `GMPY` sample waiting for
    /// it leaves the recording incomplete ([`recorder::GhostRecorder::block_lost`]). The error goes back to the caller.
    pub fn hand_rider_block<E>(
        &mut self,
        e: &Execution,
        pack: impl FnOnce() -> std::result::Result<ssx_formats::ghost::PoseBlock, E>,
    ) -> std::result::Result<(), E> {
        if let Some(slot) = e.recorded {
            match pack() {
                Ok(b) => {
                    self.buffer.set_rider_block(slot, Some(b.clone()));
                    self.recorder.after_execution(Some(b));
                }
                Err(err) => {
                    self.recorder.block_lost();
                    return Err(err);
                }
            }
        } else if let Some(slot) = e.played {
            match self.buffer.played_rider_block(slot, e.rewind.speed) {
                Some(b) => self.recorder.after_execution(Some(b)),
                None => self.recorder.block_lost(),
            }
        } else {
            self.recorder.after_execution(None);
        }
        Ok(())
    }

    /// The profile's permanent named flags into the flag store (load 0x823E23E8: save chunk 10, FNV-1 hashes); kept
    /// until the store is built, through [`Self::reset`].
    pub fn seed_named_flags(&mut self, keys: impl IntoIterator<Item = u32>) {
        for key in keys {
            self.set_named_flag(key, true);
        }
    }

    /// A UI value the objectives read as a flag (`FUN_823672F8` on `DAT_838AB660`): `HUD_RaceStarted` 0x121,
    /// `HUD_Ready` 0x124 (0x824DD290). Kept until set again.
    pub fn set_ui_flag(&mut self, id: u16, on: bool) {
        self.ui_flags.insert(id, on);
    }

    /// The store's permanent flags now, ascending — what 0x823E2338 saves; before the store is built, the seed.
    pub fn permanent_named_flags(&self) -> Vec<u32> {
        match &self.objectives {
            Some(o) => o.runner.flags.permanent_hashes(),
            None => self.named_flag_seed.iter().copied().collect(),
        }
    }

    /// A permanent named flag set or cleared from outside the scripts (the store's `set` 0x823E26A0, not temporary).
    pub fn set_named_flag(&mut self, key: u32, value: bool) {
        if value {
            self.named_flag_seed.insert(key);
        } else {
            self.named_flag_seed.remove(&key);
        }
        if let Some(o) = self.objectives.as_mut() {
            o.runner.flags.set_permanent_hash(key, value);
        }
    }
}

#[cfg(test)]
mod tests;
