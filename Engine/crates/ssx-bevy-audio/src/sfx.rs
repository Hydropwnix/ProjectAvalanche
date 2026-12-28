//! The game's sound effects (`Docs/research/audio.md` §7, §12, §13, §19): the riding SFX banks run by the AEMS runtime
//! from the ride's state through the ported controllers, the speech, the NIS audio and the helicopter's module, on the
//! game's output: the game thread reads the ride, the mixer thread runs the controllers in its command (`SSX_SFX=off`,
//! `SSX_SFX_VOLUME`, `SSX_SFX_LOG=1`, `SSX_SFX_PROFILE=1`, `SSX_ANIM_TAG_LOG=1` for the rider's `AudioEventTag`s,
//! `SSX_SPEECH=off`, `SSX_SPEECH_LANG`, `SSX_SPEECH_LOG=0`, `SSX_SPEECH_EXPLAIN=1` for the failing context conditions;
//! off in `--screenshot` unless `SSX_SFX` is set).

use std::path::Path;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use ssx_audio::content::AudioContent;
use ssx_audio::sfx::heli::HeliSounds;
use ssx_audio::sfx::speech::context::SpeechRandom;
use ssx_audio::sfx::{RiderAudioInfo, SfxEngine, TrackAudioInfo, rider_audio_info, riding_banks, track_audio_info};
use ssx_audio::sfx_avalanche::AvalancheSounds;
use ssx_audio::sfx_game::{EnvironmentSounds, RiderSounds};

use crate::RideAudioView;
use crate::music::{GameAudio, discard, output};
use crate::sfx_input::{
    FrameEvents, InputTrack, RiderPose, SpeechDrop, SpeechIn, SpeechInputs, SpeechLanguage, SpeechTrack, drive_speech,
    drop_audio_helicopter, ended_by_death, reverb_zones, ride_audio, rider_emitters, speech_enabled, speech_pilot,
};

#[derive(Resource)]
pub struct Sfx {
    /// The controllers, the speech's track and the logs' positions: the mixer thread's ([`RideSide`]).
    side: Arc<Mutex<RideSide>>,
    track: InputTrack,
    last_steps: u64,
    /// The last execution whose `AudioEventTag`s an audio frame fired ([`RideAudioView::audio_tags_after`]).
    tags_through: u64,
    /// `SSX_ANIM_TAG_LOG`: log every fired `AudioEventTag` (read once, at the level's load).
    tag_log: bool,
    /// What the first ride frame sets up once the event is known: the helicopter's bank, the speech, the intro's audio.
    pending: Option<FirstLoads>,
    /// The game time of the speech (s, 30 Hz frames).
    speech_time: f32,
    /// The intro's audio (loaded with the first ride frame, again after a respawn).
    intro: Option<crate::sfx_input::IntroAudio>,
    big_root: std::path::PathBuf,
    /// The geotag pickups already sounded.
    geotags_seen: usize,
    /// The geotag placements already sounded.
    placed_seen: usize,
    /// The launched `ui_drop` (`None`: `SSX_RIDE_EVENT`'s choice).
    event_key: Option<u32>,
    /// The boarder component's inputs as its last messages left them: held while the game's pause lasts.
    held: Option<ssx_audio::sfx_game::RideAudio>,
    /// The audio frames run in the current pause (logged at its end).
    paused_frames: u32,
    /// The `audio_objects` table (the ground object's materials).
    objects: ssx_audio::sfx_game::audio_objects::AudioObjects,
    /// The least collision impact the speech's handlers take (`audio_tuning` +0x1C, the level's engine's).
    collision_impact: f32,
    /// The launched rider (its own speech lines: a reload decides them again).
    character: String,
    /// The step's messages that no audio frame has consumed yet (a menu or a slow frame between two rides):
    /// they reach the next audio frame instead of being dropped.
    carried: Carried,
}

/// The ride's controllers on the engine, the speech's track and the logs' positions: the mixer thread's, locked only in
/// [`drive_sfx`]'s commands, which run them on the frames the game thread read ([`AudioFrame`]).
// PORT(choice): the controllers (the boarder, environment, avalanche and helicopter audio, the speech's messages) run
// on the mixer thread in the command the game thread queues each frame, because the port's engine is one object that
// the mixer renders; the game's run on its game thread, each call taking the system's lock for itself (System::Lock
// 0x82A1AE90) and queueing what reaches the voices (0x82A48C48), applied at the mixer step's drain (0x82A3EE48) — the
// calls reach the mix at the same point, the next mixer frame.
struct RideSide {
    rider: RiderSounds,
    env: EnvironmentSounds,
    avalanche: AvalancheSounds,
    heli: HeliSounds,
    speech: SpeechTrack,
    /// The placed entities' `GenericObject` components and audio objects (the marker flares' `SFX_Flare`).
    generic: ssx_audio::sfx_game::generic_object::GenericObjects,
    /// The last frame's end of the event (the results flow's `RUN_END`, [`SpeechIn::posts_run_end`]).
    finished: bool,
    log_from: usize,
    verbose: bool,
    speech_log: bool,
    /// `SSX_SFX_PROFILE=1`: the time since the last profile line (s).
    profile_t: f32,
    /// The sounds on foot (`rider.onFoot`).
    foot: crate::foot_sounds::FootSounds,
}

/// One 30 Hz audio frame as the game thread read it from the ride, applied on the mixer thread ([`RideSide::frame`]).
struct AudioFrame {
    /// The boarder component's inputs; in the game's pause the ones held from before it (`paused`: the module's own
    /// update alone).
    r: ssx_audio::sfx_game::RideAudio,
    paused: bool,
    /// The rider's `AudioEventTag`s of the executions since the last frame and the NIS's tags, fired in this order.
    events: Vec<String>,
    /// The rider on foot's feet and snowballs (`rider.onFoot`; `None` without a state on foot).
    foot: Option<crate::foot_sounds::FootFrame>,
    placed: usize,
    geotags: usize,
    race_start: bool,
    speech: SpeechIn,
    nis_message: Option<u8>,
    /// Title update 3.02's generic sound messages of the steps since the last frame (`SpeechStep::generic`).
    generic: crate::sfx_input::GenericSfx,
    heli: Option<ssx_audio::sfx::heli::HeliTransform>,
    /// The listener (the game camera: position, forward); the board's and the rider's voice's emitters' owner
    /// (`rider_pose`).
    camera: Option<([f32; 3], [f32; 3])>,
    /// Player1's `VEC_Position` (game state value 267), which the generic audio components read.
    rider_position: [f32; 3],
    rider_pose: RiderPose,
    kind: i32,
    /// The speech's game time (s).
    time: f32,
    /// The objectives' presentation type (`ssx_physics::session::Session::presentation`, the state message's +0x14).
    presentation: i32,
}

/// What a command reports: lines for the game thread's log (true: a warning).
type Lines = Vec<(bool, String)>;

impl RideSide {
    fn new(info: &TrackAudioInfo, verbose: bool) -> Self {
        Self {
            rider: RiderSounds::default(),
            env: EnvironmentSounds::new(info.ambience_index),
            avalanche: AvalancheSounds::default(),
            heli: HeliSounds::default(),
            speech: SpeechTrack::default(),
            generic: Default::default(),
            finished: false,
            log_from: 0,
            verbose,
            speech_log: !std::env::var("SSX_SPEECH_LOG").is_ok_and(|v| v == "0"),
            profile_t: 0.0,
            foot: Default::default(),
        }
    }

    /// A respawn: the controllers' module shutdown and a fresh start; the restart's reset message and level end for the
    /// remix controller, its Tricky song and the remix events object (`SfxEngine::remix_restart`).
    fn respawn(&mut self, engine: &mut SfxEngine) {
        self.rider.shutdown(engine);
        self.env.shutdown(engine);
        self.avalanche.shutdown(engine);
        self.heli.shutdown(engine);
        self.foot.respawn(engine);
        engine.kill_level_banks();
        self.speech.respawn(engine);
        self.finished = false;
        self.rider.remix_events_reset();
        engine.remix_restart();
    }

    /// One audio frame on the engine; `parts` the profile's controller, speech and helicopter / 3-D times (s).
    fn frame(&mut self, engine: &mut SfxEngine, mut f: AudioFrame, log: &mut Lines, parts: &mut [f32; 3]) {
        let profiling = engine.mixer.graph.profiling();
        let mut from = std::time::Instant::now();
        let mut part = |k: usize, from: &mut std::time::Instant| {
            if profiling {
                parts[k] += from.elapsed().as_secs_f32();
                *from = std::time::Instant::now();
            }
        };
        // the music host's remix race event type: 3 = a Deadly Descent drop
        f.r.deadly_descent = engine.remix_event_type == 3;
        engine.set_presentation(f.presentation);
        if f.paused {
            // the pause: the module's own update alone, on the inputs held from before it
            self.rider.paused_frame(engine, &f.r);
        } else {
            self.rider.update(engine, &f.r);
            // The rider's sequence `AudioEventTag`s (`ANT_TAGS_module`, `audio.md` §13.2): the board grab / release,
            // boot-binding and spin-trick events of every execution since the last frame that fired them, each once
            // (the game relays them in their execution: 0x831213E8 → 0x830E9560); then the NIS's.
            for tag in &f.events {
                // (a sound on foot is the port's own, `rider.onFoot`)
                if f.foot.is_none() || !self.foot.play(engine, tag, &f.r.weights) {
                    engine.fire_event(tag, &[]);
                }
            }
            self.env.update(engine, &f.r);
            self.avalanche.update(engine, &f.r.avalanche);
        }
        self.foot.frame(engine, f.foot.as_ref(), f.camera, (f.paused, FRAME_DT));
        // the boarder component's generic sounds (0xA86D49FD → the board SFX object's 0x830C71A8), in their order
        for m in f.generic.iter().flatten() {
            let (warn, line) = self.rider.generic.receive(engine, m, f.camera);
            if warn || self.verbose {
                log.push((warn, format!("sfx: {line}")));
            }
        }
        // (a placement's press runs before the entities' update that collects)
        for (count, (crc, name)) in
            [(f.placed, crate::sfx_input::GEOTAG_PLACED), (f.geotags, crate::sfx_input::GEOTAG_COLLECTED)]
        {
            if count == 0 {
                continue;
            }
            match engine.aems.resolve(crc, name) {
                Some(key) => {
                    for _ in 0..count {
                        engine.fire(key, &[]);
                    }
                }
                None => log.push((true, format!("sfx: no CSIS event HUD\\{name} (hudsfx_tuna.csi not loaded)"))),
            }
        }
        part(0, &mut from);
        if f.race_start {
            self.rider.race_start(engine);
        }
        // `RUN_END` (0x789B906E) reaches the HUD SFX module (0x830C5670) as well as the speech
        if f.speech.posts_run_end(self.finished) {
            self.rider.run_end();
        }
        self.finished = f.speech.finished_now();
        // the audio object manager's frame (0x830999F8): the generic components' messages of the game update (none
        // in the game's pause, which stops the components' updates), then the objects' updates with the listener
        let mut generic = Vec::new();
        if !f.paused {
            generic = self.generic.components_update(engine, f.rider_position);
        }
        if let Some((eye, look)) = f.camera {
            generic.extend(self.generic.objects_update(engine, eye, look));
        }
        if self.verbose {
            log.extend(generic.into_iter().map(|l| (false, format!("sfx: {l}"))));
        }
        let mut lines = Vec::new();
        drive_speech(engine, &f.speech, &mut self.speech, &mut lines);
        log.extend(lines.into_iter().map(|l| (false, l)));
        part(1, &mut from);
        // the 3-D audio (0x830B86B0): the listener is the game camera, the emitters the board's and the avalanche's
        // the helicopter's module (0x830E3C68 / 0x830E3BB8 / 0x830E48E0 / 0x830E5990)
        let now_ms = f.time * 1000.0;
        if let Some(m) = f.nis_message {
            self.rider.nis_state(engine, m);
            self.heli.nis_state(engine, m, now_ms);
        }
        if !f.paused {
            self.heli.frame_flags(&engine.tuning, f.r.time_dilating, f.r.time_dilation);
            if let (Some(h), Some(cam)) = (f.heli, f.camera) {
                self.heli.transform(engine, &h, cam, f.kind, now_ms);
            }
        }
        let pilot = engine.speech.as_ref().is_some_and(|sp| sp.pilot_speaking());
        self.heli.update(engine, pilot);
        let mut emitters = rider_emitters(f.rider_pose, &engine.emitters).to_vec();
        emitters.extend(self.avalanche.emitters3d(&engine.emitters));
        emitters.extend(self.heli.emitters(&engine.emitters));
        engine.sound3d_frame(f.camera, &emitters, FRAME_DT);
        part(2, &mut from);
    }

    /// After the frames: the engine's log lines, the speech's, the profile (`SSX_SFX_PROFILE=1`, every 2 s of `dt`).
    fn report(&mut self, engine: &mut SfxEngine, dt: f32, log: &mut Lines) {
        let lines = &engine.aems.log;
        for l in &lines[self.log_from.min(lines.len())..] {
            if self.verbose || !l.text.starts_with("  ") {
                log.push((false, format!("sfx {:>8.3} s  {}", l.ms / 1000.0, l.text)));
            }
        }
        if engine.aems.log.len() > 4096 {
            engine.aems.log.drain(..2048);
        }
        self.log_from = engine.aems.log.len();
        // the mixer's voice starts and ends and the stream pools' takes with their holders
        for l in engine.mixer.events.drain(..) {
            if self.verbose {
                log.push((false, format!("sfx voice {l}")));
            }
        }
        stats::VOICES.store(engine.mixer.graph.voice_count() as u64, std::sync::atomic::Ordering::Relaxed);
        if engine.mixer.graph.profiling() {
            self.profile_t += dt;
        }
        if self.profile_t >= 2.0 {
            let secs = std::mem::take(&mut self.profile_t);
            let top: Vec<String> = engine
                .mixer
                .graph
                .take_profile()
                .iter()
                .take(14)
                .map(|(name, ns, n)| format!("{name} {:.2} ({n})", *ns as f64 * 1e-6 / f64::from(secs)))
                .collect();
            log.push((false, format!("sfx profile (ms/s, blocks): {}", top.join(", "))));
        }
        if let Some(sp) = engine.speech.as_mut() {
            for l in sp.log.drain(..) {
                if self.speech_log {
                    log.push((false, format!("speech {l}")));
                }
            }
        }
    }
}

#[derive(Default)]
struct Carried {
    speech: Option<crate::sfx_input::SpeechStep>,
    trick_update: Option<(i32, i32)>,
    rider_dead: bool,
    /// The steps' landing messages no unpaused audio frame has taken yet, oldest first.
    lands: Vec<ssx_audio::sfx_game::LandMsg>,
    placed: usize,
    geotags: usize,
    /// The intro's frames (the NIS scene's entered tags, the race flow's NIS message) of fresh steps that no audio
    /// frame has taken yet, oldest first: one per audio frame ([`hold_intro_frame`]).
    intro: std::collections::VecDeque<crate::sfx_input::IntroFrame>,
}

/// The intro frames [`Carried`] holds at most (one second of audio frames).
const INTRO_FRAMES_HELD: usize = 30;

/// Queues a fresh step's intro frame for the audio frames.
// PORT(choice): the port observes the ride once per Bevy frame with new steps and runs the audio frames on their own
// 30 Hz clock, so a Bevy frame can end with no audio frame (at 40+ frames a second about one in four): its intro frame
// waits for the next audio frame, in order, instead of being dropped (before, a scene's tags of such a frame never
// fired — the Rockies Deadly Descent's `trigger_DD_Bed` and `trigger_DD_Seq_1` at tick 1 of sc01). Past 30 waiting
// frames a new one joins the newest (its tags appended, a message only where it had none, the newest helicopter).
// The console runs one audio frame per game frame (0x8236E098 → 0x83084DC0 → 0x83088418) after its simulation step,
// so nothing waits there.
fn hold_intro_frame(q: &mut std::collections::VecDeque<crate::sfx_input::IntroFrame>, f: crate::sfx_input::IntroFrame) {
    let full = q.len() >= INTRO_FRAMES_HELD;
    match q.back_mut() {
        Some(last) if full => {
            last.tags.extend(f.tags);
            last.nis_message = last.nis_message.or(f.nis_message);
            last.heli = f.heli.or(last.heli);
        }
        _ => q.push_back(f),
    }
}

#[derive(Clone)]
struct SpeechPending {
    big_root: std::path::PathBuf,
    rider: RiderAudioInfo,
    track: TrackAudioInfo,
    /// The track's name ([`SfxLevel::track_name`]).
    track_name: String,
    /// Speech off (`SSX_SPEECH=off`): only the helicopter and the intro are set up.
    speech: bool,
    lang: SpeechLanguage,
    deadly_descent: bool,
    /// The run's speech RNG ([`SpeechRng`]).
    rng: SpeechRandom,
    /// The run's game info race block ([`SpeechRace`]).
    race: ssx_audio::sfx::speech::game::GameInfoRace,
    /// The level's engine's `audio_tuning`.
    tuning: ssx_audio::sfx_game::AudioTuning,
}

/// A level's SFX, loaded off the main thread: the engine with the riding banks and the level's Tuna projects (not the
/// front end's: the SFX module unloads its slot, `fe_sfx` and `SSX_FE_SFX`, before it loads a level's), the interior
/// reverb.
pub struct SfxLevel {
    engine: SfxEngine,
    info: TrackAudioInfo,
    rider: RiderAudioInfo,
    character: String,
    big_root: std::path::PathBuf,
    volume: f32,
    verbose: bool,
    event_key: Option<u32>,
    lang: SpeechLanguage,
    objects: ssx_audio::sfx_game::audio_objects::AudioObjects,
    /// The track's name (its objects' placements for the generic audio components).
    track_name: String,
    /// The first ride frame's loads, started before the level's spawn ([`start_first_loads`]).
    first: Option<FirstLoads>,
}

/// Registers the SFX once at app build, without data: the shared output and the per-frame driver's state; the driver
/// itself ([`gather_step_messages`], [`drive_sfx`]) reads the ride, the world's, and is the shell's system
/// (`audio_bridge`, registered beside this).
pub fn register(app: &mut App) {
    output(app);
    if app.world().contains_resource::<SfxRegistered>() {
        return;
    }
    app.insert_resource(SfxRegistered)
        .init_resource::<SpeechRng>()
        .init_resource::<SpeechRace>()
        .init_resource::<SpeechGameVars>()
        .init_resource::<StepMessages>();
}

#[derive(Resource)]
struct SfxRegistered;

/// The ride steps' messages for the audio (`MsgTriggerRaceStart`, `MsgRiderDead`, the death timer's end, the banks'
/// flushes, `MsgScoreTrickUpdate`), gathered after every step until [`drive_sfx`] takes them: after a slow frame the
/// ride runs several steps in one (`FixedUpdate`), and the game's audio gets each message as it is sent (its
/// subscriptions; `audio.md` §24.6), not the newest step's alone. A race start dropped that way left the ride
/// without its Tricky song and remix posts (the controller's +0x68).
#[derive(Resource, Default)]
pub struct StepMessages {
    /// The ride step the messages are gathered through.
    through: u64,
    /// The steps gathered since the last take.
    steps: u32,
    speech: Option<crate::sfx_input::SpeechStep>,
    rider_dead: bool,
    trick_update: Option<(i32, i32)>,
    /// The landing messages the boarder audio component's `MsgRiderLand` handler made in the steps' post-steps.
    lands: Vec<ssx_audio::sfx_game::LandMsg>,
    /// The boarder audio components' state the steps move on (kept by [`Self::take`]; a new ride's or a respawn's
    /// steps start it afresh, as the game builds the components anew).
    boarders: crate::sfx_input::BoarderTrack,
}

impl StepMessages {
    /// Step `steps`'s messages added (`step` makes them from the boarder components' state; `None`: a step without an
    /// execution); a ride whose steps went back (a respawn, the next ride) starts afresh, and a step already gathered
    /// adds nothing.
    fn add(
        &mut self,
        steps: u64,
        step: impl FnOnce(&mut crate::sfx_input::BoarderTrack) -> Option<crate::sfx_input::SpeechStep>,
        trick_update: Option<(i32, i32)>,
        land: Option<ssx_audio::sfx_game::LandMsg>,
    ) {
        if steps == self.through {
            return;
        }
        if steps < self.through {
            *self = Self::default();
        }
        self.through = steps;
        self.steps = self.steps.saturating_add(1);
        self.lands.extend(land);
        let Some(step) = step(&mut self.boarders) else { return };
        self.rider_dead |= step.rider_dead.is_some();
        self.speech = crate::sfx_input::SpeechStep::merge(self.speech, Some(step));
        self.trick_update = trick_update.or(self.trick_update);
    }

    /// The gathered messages, taken (the step they reach stays).
    fn take(&mut self) -> Self {
        std::mem::replace(self, Self { through: self.through, boarders: self.boarders, ..Self::default() })
    }
}

/// After each ride step (the fixed clock's in `FixedUpdate`, the frame clock's in `Update`): its messages kept. The
/// shell's system hands the ride over (`audio_bridge`).
pub fn gather_step_messages(ride: &RideAudioView, sfx: &Sfx, messages: &mut StepMessages) {
    let step = |boarders: &mut crate::sfx_input::BoarderTrack| {
        let (s, session, world) = (ride.state, ride.session, ride.world);
        let (objects, impact) = (&sfx.objects, sfx.collision_impact);
        ride.last_exec.map(|e| crate::sfx_input::SpeechStep::new(e, s, session, world, objects, impact, boarders))
    };
    let trick_update = ride.state.score.trick_update.map(|r| (r.kind as i32, r.interaction));
    // the step's `MsgRiderLand`, handled in its post-step (0x82AB7F10) on the rider after it
    let land = ride.last_exec.and_then(|e| e.rider_land).map(|v| crate::sfx_input::land_message(ride.state, v));
    messages.add(ride.steps, step, trick_update, land);
}

/// The speech RNG (0x839525E0) for the whole run: seeded once at the audio's start (0x83088290 → 0x835FD7A0 with −1,
/// the time base) and shared by every level's speech.
#[derive(Resource)]
struct SpeechRng(SpeechRandom);

/// The game info's race block (`ssx_audio::sfx::speech::game::GameInfoRace`) for the whole run: the game info is the
/// audio's, built once at its start (0x83088608 → 0x8308AE20), and no level's set-up resets the block.
#[derive(Resource, Default)]
struct SpeechRace(ssx_audio::sfx::speech::game::GameInfoRace);

/// The game manager's speech variables (`FUN_824F8BA8` and `FUN_824F93B8`, `ssx_audio::sfx::speech::game_vars`):
/// their statics are the process's, as on the console, so the resource outlives the levels.
#[derive(Resource, Default)]
pub struct SpeechGameVars {
    writer: ssx_audio::sfx::speech::game_vars::GameVars,
    /// The lighting conditions' `audio_game_info` records (the attribute database's), read with a level's first
    /// loads.
    lighting: ssx_audio::sfx::speech::game_vars::LightingAudio,
}

impl Default for SpeechRng {
    fn default() -> Self {
        Self(SpeechRandom::boot())
    }
}

/// Loads the SFX of `track` off the main thread for the event `SSX_RIDE_EVENT` picks.
pub fn load_level(
    big_root: Option<&Path>,
    track: &str,
    character: &str,
    lang: SpeechLanguage,
    screenshot: bool,
) -> Option<SfxLevel> {
    load_level_event(big_root, track, character, SfxLaunch::default(), lang, screenshot)
}

/// What a launch from the front end gives a level's SFX: the event and the game setup block's speech part (a Deadly
/// Descent's NIS bank, [`ssx_audio::sfx::dd_nis_descr`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct SfxLaunch<'a> {
    pub event_key: Option<u32>,
    pub block: Option<&'a ssx_audio::sfx::speech::launch::LaunchBlock>,
}

/// Loads the SFX of `track` off the main thread for the `launch`, the rider and the pilot speaking `lang`; `None`
/// without data or with `SSX_SFX=off`.
pub fn load_level_event(
    big_root: Option<&Path>,
    track: &str,
    character: &str,
    launch: SfxLaunch,
    lang: SpeechLanguage,
    screenshot: bool,
) -> Option<SfxLevel> {
    let mode = std::env::var("SSX_SFX").unwrap_or_default().to_ascii_lowercase();
    if matches!(mode.as_str(), "off" | "0" | "false") || (screenshot && mode.is_empty()) {
        return None;
    }
    let Some(big_root) = big_root else {
        ssx_core::eprintln!("warning: sfx unavailable: no extracted archive root");
        return None;
    };
    // the track's range / peak audio game info
    let info = track_audio_info(big_root, track).unwrap_or_else(|e| {
        ssx_core::eprintln!("warning: sfx: no audio game info for {track} ({e:#}); the generic one");
        TrackAudioInfo::generic()
    });
    let rider = rider_audio_info(big_root, character).unwrap_or_else(|e| {
        ssx_core::eprintln!("warning: sfx: no audio game info for {character} ({e:#}); the generic one");
        RiderAudioInfo::generic()
    });
    // the NIS's bank: a Deadly Descent's opening exchange with the block's hold (0x830954B0)
    let nis = launch.block.and_then(|b| ssx_audio::sfx::dd_nis_descr(b, &info, lang.name()));
    // the random trick set / hot-swap bank: `GlobalRandom_Below`, the game's global generator
    let below = &mut |_: &str, n| ssx_assets::career::random::below(n);
    let banks = match riding_banks(big_root, &info, &rider, nis.as_deref(), below) {
        Ok(b) => b,
        Err(e) => {
            ssx_core::eprintln!("warning: sfx unavailable: {e:#}");
            return None;
        }
    };
    let names: Vec<&str> = banks.iter().map(String::as_str).collect();
    let mut engine = match SfxEngine::load(big_root, &names) {
        Ok(e) => e,
        Err(e) => {
            ssx_core::eprintln!("warning: sfx unavailable: {e:#}");
            return None;
        }
    };
    // the SFX module's level slots (0x83095D70, state 2): the UI sounds' front-end entries have no routes in a level
    engine.set_tuna_projects(&ssx_audio::sfx_tuna::Project::LEVEL);
    // the banks' RAM sounds decoded on the loader's thread (`sfx_mixer::decode_ram_sounds`; the same frames)
    let start = std::time::Instant::now();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    match engine.decode_ram_sounds(threads) {
        Ok((n, bytes)) => ssx_core::eprintln!(
            "sfx: {n} RAM sounds decoded ahead ({:.1} MiB, {:.2} s)",
            bytes as f64 / (1024.0 * 1024.0),
            start.elapsed().as_secs_f32()
        ),
        Err(e) => ssx_core::eprintln!("warning: sfx: RAM sounds not decoded ahead ({e:#}); at their voices' start"),
    }
    if engine.mixer.graph.profiling() {
        // `SSX_SFX_PROFILE=1`: the decoded sizes, largest first
        let sizes = engine.mixer.decoded_ram_sizes();
        let total: usize = sizes.iter().map(|s| s.2 * s.3).sum::<usize>().max(1);
        let mut run = 0;
        for (k, (bank, idx, frames, ch)) in sizes.iter().enumerate() {
            run += frames * ch;
            if k < 30 || k % 50 == 0 {
                ssx_core::eprintln!(
                    "sfx ram {k:>4}: {bank} {idx} {frames} frames × {ch} ({:.1}% cumulative)",
                    run as f64 * 100.0 / total as f64
                );
            }
        }
    }
    let verbose = std::env::var("SSX_SFX_LOG").is_ok_and(|v| v == "1");
    engine.set_verbose(verbose);
    // packages' sounds (modding M5): none mounted, none decided, and the engine plays the disc's
    let decision =
        ssx_assets::content::GameContent::of(big_root).sound_overrides_for(Some(lang.code()), Some(character));
    if !decision.sounds.is_empty() {
        for id in engine.set_overrides(&decision.sounds) {
            ssx_core::eprintln!("warning: sfx: {id}: no interface of the level's engine defines it");
        }
    }
    // the gameplay start's interior reverb (SFX_Wet's ReverbIR1)
    if let Err(e) = engine.start_reverb(big_root, &info) {
        ssx_core::eprintln!("warning: sfx reverb unavailable: {e:#}");
    }
    let volume = std::env::var("SSX_SFX_VOLUME").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32).clamp(0.0, 1.0);
    ssx_core::eprintln!("sfx: {} banks ({})", banks.len(), banks.join(", "));
    let objects = ssx_audio::sfx_game::audio_objects::AudioObjects::load(big_root).unwrap_or_else(|e| {
        ssx_core::eprintln!("warning: audio_objects unavailable: {e:#}");
        Default::default()
    });
    Some(SfxLevel {
        objects,
        engine,
        info,
        rider,
        character: character.to_string(),
        big_root: big_root.to_path_buf(),
        volume,
        verbose,
        event_key: launch.event_key,
        lang,
        track_name: track.to_string(),
        first: None,
    })
}

/// The speech's inputs of the level `l`: `deadly_descent` the music's remix race event type 3 (a Deadly Descent drop).
fn speech_pending(world: &mut World, l: &SfxLevel, deadly_descent: bool) -> SpeechPending {
    SpeechPending {
        big_root: l.big_root.clone(),
        rider: l.rider.clone(),
        track: l.info.clone(),
        track_name: l.track_name.clone(),
        speech: speech_enabled(),
        lang: l.lang,
        deadly_descent,
        rng: world.get_resource_or_insert_with(SpeechRng::default).0.clone(),
        race: world.get_resource_or_insert_with(SpeechRace::default).0.clone(),
        tuning: l.engine.tuning,
    }
}

/// Starts the first ride frame's loads ([`FirstLoads`]) of a loaded level before its spawn, from the level's own
/// inputs: its ride, the music's remix race event type ([`crate::music::MusicLevel::remix_event_type`]) and its
/// drop, which [`start_level`] would read from the world they enter at the spawn.
// `Docs/architecture/performance.md` §42
// PORT(choice): the first ride frame's loads start when the level's data arrives, before its textures go up, instead of
// at its spawn: the spawn frame waited 16-38 ms for them in `drive_sfx` (alps0101, the heli drop; development laptop,
// `trace_chrome`) once the rest of its work had left it. Their inputs are the ones the spawn would hand them (the same
// ride, remix type and drop; the run's speech RNG handle, cloned, not drawn from) and the first ride frame applies their
// result as before; the console's loader threads are not decoded.
pub fn start_first_loads(
    world: &mut World,
    level: Option<&mut SfxLevel>,
    ride: Option<&RideAudioView>,
    remix_event_type: Option<i32>,
    drop: Option<u32>,
) {
    let (Some(l), Some(ride)) = (level, ride) else { return };
    let pending = speech_pending(world, l, remix_event_type == Some(3));
    l.first = Some(FirstLoads::start(pending, RideInputs::of(ride, l.event_key), drop));
}

/// Starts a level's SFX on the main thread (after `music::start_level`): the engine plugged with the player's settings;
/// `ride` finds the ride in the world (the world's, [`crate::RideLookup`]).
pub fn start_level(world: &mut World, level: Option<SfxLevel>, ride: crate::RideLookup) {
    let Some(mut l) = level else { return };
    if let Some(s) = world.get_resource::<crate::music::frontend::AudioSettingsRes>() {
        l.engine.apply_settings(&s.0);
    }
    // the music host's remix race event type: 3 = a Deadly Descent drop
    let deadly_descent = world.get_resource::<crate::music::RemixEventType>().is_some_and(|r| r.0 == 3);
    // the first ride frame's loads started before the spawn ([`start_first_loads`]), else their inputs
    let first = match l.first.take() {
        Some(first) => Ok(first),
        None => Err(speech_pending(world, &l, deadly_descent)),
    };
    let side = Arc::new(Mutex::new(RideSide::new(&l.info, l.verbose)));
    let collision_impact = l.engine.tuning.collision_impact();
    if let Some(g) = world.get_resource::<GameAudio>() {
        let (mut engine, volume) = (l.engine, l.volume);
        g.post(move |m, _| {
            engine.remix_event_type = m.remix_event_type;
            discard(m.sfx.replace(engine));
            (m.sfx_volume, m.swapped) = (volume, true);
        });
    }
    let character = l.character;
    // the ride is in the world (the game's level): its first frame's loads start now, unless they started before
    let pending = Some(match first {
        Ok(first) => first,
        Err(pending) => {
            let drop = world.get_resource::<crate::music::AudioDrop>().and_then(|d| d.0);
            match ride(world) {
                Some(ride) => FirstLoads::start(pending, RideInputs::of(&ride, l.event_key), drop),
                None => FirstLoads::Waiting(Box::new(pending)),
            }
        }
    });
    world.insert_resource(Sfx {
        side,
        track: InputTrack::default(),
        last_steps: 0,
        tags_through: 0,
        tag_log: std::env::var("SSX_ANIM_TAG_LOG").is_ok(),
        pending,
        speech_time: 0.0,
        intro: None,
        big_root: l.big_root,
        geotags_seen: 0,
        placed_seen: 0,
        event_key: l.event_key,
        held: None,
        paused_frames: 0,
        objects: l.objects,
        collision_impact,
        character,
        carried: Carried::default(),
    });
    world.insert_resource(StepMessages::default());
}

impl Sfx {
    /// The launched rider's name or id.
    pub fn character(&self) -> &str {
        &self.character
    }
}

/// Ends a level's SFX: with the front end's audio the level's engine stays in the output until the front end's takes
/// its place (no hole between the level's sound and the menu's); without one it goes now.
pub fn end_level(world: &mut World) {
    if !world.contains_resource::<crate::music::frontend::FrontEndAudio>()
        && let Some(g) = world.get_resource::<GameAudio>()
    {
        // (a level's engine holds its decoded banks: freed off the mixer thread)
        g.post(|m, _| discard(m.sfx.take()));
    }
    world.remove_resource::<Sfx>();
}

/// Sets up the SFX for `track` in one go (`--ride`, `--screenshot`); fails soft. `ride` finds the ride in the world
/// ([`start_level`]); the frame's systems are the shell's (`audio_bridge::register`).
pub fn insert(
    app: &mut App,
    big_root: Option<&Path>,
    track: &str,
    character: &str,
    screenshot: bool,
    ride: crate::RideLookup,
) {
    // the viewer has no text language: English, or `SSX_SPEECH_LANG`
    let lang = app.world().get_resource::<SpeechLanguage>().copied().unwrap_or_else(|| SpeechLanguage::of(None));
    let Some(level) = load_level(big_root, track, character, lang, screenshot) else { return };
    register(app);
    start_level(app.world_mut(), Some(level), ride);
}

/// Timing counters of [`drive_sfx`] for `SSX_PERF`: calls, the game thread's time, the longest call, its command's time
/// on the mixer thread, the voices.
pub mod stats {
    use std::sync::atomic::{AtomicU64, Ordering};

    pub static CALLS: AtomicU64 = AtomicU64::new(0);
    pub static NS: AtomicU64 = AtomicU64::new(0);
    pub static MAX_NS: AtomicU64 = AtomicU64::new(0);
    pub static COMMAND_NS: AtomicU64 = AtomicU64::new(0);
    pub static VOICES: AtomicU64 = AtomicU64::new(0);

    pub fn add(ns: u64) {
        CALLS.fetch_add(1, Ordering::Relaxed);
        NS.fetch_add(ns, Ordering::Relaxed);
        MAX_NS.fetch_max(ns, Ordering::Relaxed);
    }

    pub fn command(ns: u64) {
        COMMAND_NS.fetch_add(ns, Ordering::Relaxed);
    }
}

/// The game's frame rate for the audio component's messages (the ride's 30 Hz snapshots).
const FRAME_DT: f32 = 1.0 / 30.0;

#[derive(Default)]
struct Accum(f32);

/// Adds a [`drive_sfx`] call to [`stats`] when it ends.
struct DriveTimer {
    start: std::time::Instant,
}

impl Drop for DriveTimer {
    fn drop(&mut self) {
        stats::add(self.start.elapsed().as_nanos() as u64);
    }
}

/// The ride's event: the launched `ui_drop` (a key not on the drop: none), else the drop's the asset viewer picks.
// PORT(choice): a map's ride launches no `ui_drop` (`shell/game_mode/maps.rs` loads its sounds without an event key),
// so its sounds take the asset viewer's choice among its world's events — on a layout its drop's `race` event by
// default (the helicopter bank, the intro scripts, `UI_DropWarning`, the tutorial flag), on a new track none; the
// drawn helicopter of a layout is its base `ui_drop`'s (`ssx_physics::map::MapHeli`). The console has no maps.
fn ride_event(ride: &RideAudioView, launched: Option<u32>) -> Option<ssx_physics::event::EventDef> {
    ssx_physics::event::level_event(&ride.world.events, launched, ssx_bevy_core::ride_shared::viewer_event_choice)
        .cloned()
}

/// What the first ride frame's loads read of the ride: its event, the speech's event kind, the intro.
struct RideInputs {
    event: Option<ssx_physics::event::EventDef>,
    kind: ssx_audio::sfx::speech::game::EventKind,
    intro: Option<Arc<ssx_physics::nis::IntroAssets>>,
}

impl RideInputs {
    fn of(ride: &RideAudioView, launched: Option<u32>) -> Self {
        Self {
            event: ride_event(ride, launched),
            kind: crate::sfx_input::speech_kind(ride.session),
            intro: ride.intro.cloned(),
        }
    }
}

/// The first ride frame's loads ([`FirstFrameLoads`], [`IntroLoad`]): on their own thread from the level's stage
/// ([`start_first_loads`]) or its spawn, taken by the first ride frame; without a ride at the level's start (the asset
/// viewer sets its SFX up before its ride), loaded by that frame.
enum FirstLoads {
    /// Boxed: the inputs are some 200 bytes beside the handle's 24, made once per level.
    Waiting(Box<SpeechPending>),
    Loading(std::thread::JoinHandle<(FirstFrameLoads, IntroLoad)>),
}

impl FirstLoads {
    // `Docs/architecture/performance.md` §28.4
    // PORT(choice): the first ride frame's loads (the helicopter's bank with its RAM sounds decoded, the speech's
    // tables and banks, the intro's scripts and NIS scenes) run on their own thread from the level's spawn (the game's
    // shell starts them when the level's data arrives, before its textures go up: `start_first_loads`), and the
    // first ride frame takes their result (waiting for the rest if any): on the game thread they were 0.23 s of the
    // 0.52 s spawn frame (alps0101, development laptop, `trace_chrome`), and the level's startup schedules (0.18 s) now
    // run beside them. The loads read only the level's data and the run's speech RNG handle (cloned, not drawn from),
    // so their results are the same; the frame that applies them is the same. The console's loader threads are not
    // decoded.
    fn start(p: SpeechPending, ride: RideInputs, drop: Option<u32>) -> Self {
        let fallback = p.clone();
        let spawned = std::thread::Builder::new().name("sfx-first-loads".into()).spawn(move || {
            let big_root = p.big_root.clone();
            (FirstFrameLoads::load(p, &ride, drop), IntroLoad::load(&big_root, &ride))
        });
        match spawned {
            Ok(thread) => FirstLoads::Loading(thread),
            Err(e) => {
                warn!("sfx: no thread for the first ride frame's loads ({e}): that frame loads them");
                FirstLoads::Waiting(Box::new(fallback))
            }
        }
    }
}

/// The first ride frame's loading: the helicopter (0xA8, `DropSetup_SetHelicopter`), the speech.
struct FirstFrameLoads {
    heli: u32,
    bank: anyhow::Result<(ssx_audio::sfx_aems::Bank, ssx_audio::sfx_mixer::DecodedRam)>,
    speech: Option<anyhow::Result<(ssx_audio::sfx::speech::Speech, ssx_audio::sfx::speech::SpeechSetup)>>,
    /// The game thread's, taken before the rest goes to the mixer: `FUN_824F93B8`'s records.
    lighting: Option<ssx_audio::sfx::speech::game_vars::LightingAudio>,
    /// The placements with a `GenericObject` component (taken by the game thread, which sets them up).
    generic: Option<anyhow::Result<Vec<ssx_audio::sfx_game::generic_object::GenericPlacement>>>,
}

impl FirstFrameLoads {
    fn load(p: SpeechPending, ride: &RideInputs, drop: Option<u32>) -> Self {
        let heli = drop_audio_helicopter(&p.big_root, ride.event.as_ref());
        let bank = ssx_audio::sfx::heli::helicopter_bank(&p.big_root, heli).and_then(|name| {
            let bank = ssx_audio::sfx_aems::Bank::load(&p.big_root, &name)?;
            let ram = ssx_audio::sfx_mixer::decode_ram_sounds(&bank)?;
            Ok((bank, ram))
        });
        let speech = p.speech.then(|| {
            let pilot = speech_pilot(&p.big_root, heli)?;
            let setup = SpeechDrop {
                big_root: &p.big_root,
                rider: &p.rider,
                track: &p.track,
                pilot,
                kind: ride.kind,
                drop,
                deadly_descent: p.deadly_descent,
                rng: p.rng,
                race: p.race,
                random: ssx_assets::career::random::Source::Global,
                lang: p.lang,
                tuning: p.tuning,
            }
            .setup();
            Ok((ssx_audio::sfx::speech::Speech::load(&p.big_root, &setup)?, setup))
        });
        let lighting = ssx_audio::sfx::speech::lighting_audio_game_info(&p.big_root)
            .inspect_err(|e| {
                warn!("speech: no lighting audio_game_info records ({e:#}): SKY_CONDITION / TIME_OF_DAY 0")
            })
            .ok();
        let generic = Some(ssx_audio::sfx_game::generic_object::placements(&p.big_root, &p.track_name, drop));
        Self { heli, bank, speech, lighting, generic }
    }

    /// Plugs the loaded parts into the engine (in the command, on the mixer thread).
    fn apply(self, engine: &mut SfxEngine, log: &mut Lines) {
        let heli = self.heli;
        match self.bank {
            Ok((bank, ram)) => {
                engine.add_loaded_bank(bank, ram);
                log.push((false, format!("sfx: helicopter {heli:08x}'s bank loaded")));
            }
            Err(e) => log.push((true, format!("sfx: no helicopter bank ({e:#})"))),
        }
        match self.speech {
            Some(Ok((speech, setup))) => {
                // (the first ride frame's: the engine has no speech before it)
                engine.set_speech(speech);
                log.push((
                    false,
                    format!(
                        "speech: {} {} with pilot {}, region {}",
                        setup.lang, setup.rider, setup.pilot, setup.region_id
                    ),
                ));
            }
            Some(Err(e)) => log.push((true, format!("speech unavailable: {e:#}"))),
            None => {}
        }
    }
}

/// A (re)start's intro audio, loaded without the mix's lock: the
/// scripts, `UI_DropWarning`, the tutorial flag (0x823F74D8).
struct IntroLoad {
    drop_warning: i32,
    tutorial: bool,
    intro: crate::sfx_input::IntroAudio,
}

impl IntroLoad {
    fn load(big_root: &Path, ride: &RideInputs) -> Self {
        let def = ride.event.as_ref();
        let drop_warning =
            def.and_then(|d| ssx_audio::sfx_avalanche::ui_drop_warning(big_root, d.key).ok()).unwrap_or(0);
        let tutorial = def.is_some_and(|d| ssx_audio::musicbox::TUTORIAL_DROPS.contains(&d.key));
        let scripts: &[String] = def.map_or(&[], |d| &d.scripts);
        let intro = crate::sfx_input::IntroAudio::load(big_root, ride.intro.as_ref(), scripts).unwrap_or_else(|e| {
            warn!("intro audio: {e:#}");
            Default::default()
        });
        Self { drop_warning, tutorial, intro }
    }
}

/// What the SFX frame reads of the game: the clock, the game camera (the listener), the music's drop; and what it
/// keeps ([`drive_sfx`]: the ride and the layers above the audio come from the shell's system, [`SfxGame`]).
#[derive(bevy::ecs::system::SystemParam)]
pub struct SfxWorld<'w, 's> {
    time: Res<'w, Time>,
    cameras: Query<
        'w,
        's,
        (&'static GlobalTransform, &'static Camera, Has<ssx_bevy_core::camera::GamePostCamera>),
        ssx_bevy_core::model_view::GameCamera3d,
    >,
    drop: Option<Res<'w, crate::music::AudioDrop>>,
    /// The chase camera's `INT_CameraType` (`CameraTypeLink`; the game's shell has it, the viewer's ride not).
    camera_type: Option<Res<'w, ssx_bevy_core::world_bridge::CameraTypeLink>>,
    game_vars: ResMut<'w, SpeechGameVars>,
    sfx: ResMut<'w, Sfx>,
    steps: ResMut<'w, StepMessages>,
    game: Res<'w, GameAudio>,
    acc: Local<'s, Accum>,
}

/// What the SFX frame reads of the layers above the audio, as the shell's system reads them each frame
/// ([`drive_sfx`]).
pub struct SfxGame<'a> {
    /// The game's UI: the front end's flow manager (its game mode) and the UI value table (the game's shell has it).
    pub ui: Option<SfxUi>,
    /// The lighting service (interface 0xC0A661E8): its condition in force.
    pub lighting: Option<u32>,
    /// The `Weather` audio component's message (0x83129278 → 0x2FC157EE): the level's particle world's WeatherManager
    /// as its last update (the particles' manager update of the last frame) left it, read where the frame reads it
    /// (the read joins a particle step still in flight).
    pub weather: &'a mut dyn FnMut() -> Option<ssx_audio::sfx::speech::game::WeatherMsg>,
}

/// What the SFX frame reads of the game's UI: the front end's game mode (`None` without the front end) and
/// `EQUIPMENT_survival_score` (the UI value 0x6C).
#[derive(Clone, Copy, Debug)]
pub struct SfxUi {
    pub game_mode: Option<i32>,
    pub survival_score: i32,
}

/// One frame of the game manager's speech variables (`FUN_824F8BA8`, then `FUN_824F93B8` with the lighting service's
/// condition, from the audio manager's update 0x824F9BE0, which runs in the level's frame state 3: not while the shell
/// holds the ride for the level's load, a restart or the quit; in the pause menu with a step of 0): the queued pairs and
/// the `GAME_MODE`, `SKY_CONDITION` and `TIME_OF_DAY` the store then holds.
fn level_game_vars(
    ride: &RideAudioView,
    ui: Option<SfxUi>,
    lighting: Option<u32>,
    sim_dt: f32,
    vars: &mut SpeechGameVars,
) -> crate::sfx_input::LevelGameVars {
    let mut pairs = Vec::new();
    let writer = &mut vars.writer;
    if !ride.hold || ride.paused {
        let f = ssx_audio::sfx::speech::game_vars::GameVarsIn {
            game_mode: ui.and_then(|u| u.game_mode),
            player: Some(crate::sfx_input::player_game_vars(ride.state, sim_dt, ride.paused)),
            // `EQUIPMENT_survival_score`
            survival_score: ui.map_or(0, |u| u.survival_score),
        };
        writer.frame(&f, &mut pairs);
        // `FUN_824F93B8`: nothing without the lighting service
        if let Some(condition) = lighting {
            writer.lighting(condition, &vars.lighting, &mut pairs);
        }
    }
    crate::sfx_input::LevelGameVars { pairs, game_mode: writer.game_mode_var(), sky: writer.sky_vars() }
}

/// Per frame: at 30 Hz, the ride's state read into audio frames, which one command runs through the controllers →
/// CSIS calls on the mixer thread; a respawn restarts them.
/// The shell's system hands the ride and the game's inputs over (`audio_bridge`; the ride is the world's, above this
/// crate).
pub fn drive_sfx(ride: &RideAudioView, from: SfxGame, world: SfxWorld) {
    let SfxWorld { time, cameras, drop, camera_type, mut game_vars, mut sfx, mut steps, game, mut acc } = world;
    let SfxGame { ui, lighting, weather } = from;
    // the audio manager's camera word (0x824F86A0 → 0x83084B78): 3 with `INT_CameraType_Reverse` (2); without the
    // shell's link the drop's own type
    let reverse_camera = match camera_type.and_then(|l| l.current) {
        Some(t) => t == ssx_bevy_core::world_bridge::CAMERA_TYPE_REVERSE,
        None => ride.world.survival.avalanche.reverse_cam,
    };
    let _timer = DriveTimer { start: std::time::Instant::now() };
    let launched = sfx.event_key;
    let (mut loads, first_intro) = match sfx.pending.take() {
        Some(FirstLoads::Waiting(p)) => {
            let inputs = RideInputs::of(ride, launched);
            let big_root = p.big_root.clone();
            let loads = FirstFrameLoads::load(*p, &inputs, drop.as_ref().and_then(|d| d.0));
            (Some(loads), Some(IntroLoad::load(&big_root, &inputs)))
        }
        Some(FirstLoads::Loading(thread)) => match thread.join() {
            Ok((loads, intro)) => (Some(loads), Some(intro)),
            Err(_) => {
                error!(
                    "sfx: the first ride frame's loads failed (their thread panicked): no helicopter bank or speech"
                );
                (None, None)
            }
        },
        None => (None, None),
    };
    if let Some(records) = loads.as_mut().and_then(|l| l.lighting.take()) {
        game_vars.lighting = records;
    }
    // the generic audio components (0x83117540) of the level's placed entities, set up from `audio_objects`
    let generic = loads.as_mut().and_then(|l| l.generic.take()).map(|g| match g {
        Ok(placements) => {
            let g = ssx_audio::sfx_game::generic_object::GenericObjects::new(&placements, &sfx.objects);
            info!("sfx: {} generic audio component(s), {} active", placements.len(), g.active());
            g
        }
        Err(e) => {
            warn!("sfx: no generic audio components ({e:#})");
            Default::default()
        }
    });
    let respawn = ride.steps < sfx.last_steps;
    let intro_load = first_intro
        .or_else(|| {
            (sfx.intro.is_none() || respawn).then(|| IntroLoad::load(&sfx.big_root, &RideInputs::of(ride, launched)))
        })
        .map(|i| {
            sfx.intro = Some(i.intro);
            (i.drop_warning, i.tutorial)
        });
    // the intro's audio of the newest step (a new NIS loads its scenes here)
    let fresh = ride.steps != sfx.last_steps;
    let fresh_intro = if fresh { sfx.intro.as_mut().map(|i| i.frame(ride.state, ride.heli)) } else { None };
    acc.0 += time.delta_secs();
    let sfx = &mut *sfx;
    if respawn {
        sfx.track = InputTrack::default();
        sfx.held = None;
    }
    // the messages of the steps since the last call, once (a MsgRiderDead reaches the next frame)
    let gathered = steps.take();
    if gathered.speech.is_some_and(|s| s.race_start) {
        info!(
            "sfx: the race start (ride step {}, {} step(s) since the last audio frame): the remix and Tricky posts on",
            gathered.through, gathered.steps
        );
    }
    let mut rider_dead = gathered.rider_dead;
    let mut speech_events = gathered.speech;
    sfx.last_steps = ride.steps;
    if respawn {
        sfx.carried = Carried::default();
        sfx.tags_through = 0;
    }
    let carried = std::mem::take(&mut sfx.carried);
    let mut intro_frames = carried.intro;
    if let Some(f) = fresh_intro {
        hold_intro_frame(&mut intro_frames, f);
    }
    rider_dead |= carried.rider_dead;
    speech_events = crate::sfx_input::SpeechStep::merge(carried.speech, speech_events);
    // the steps' `MsgScoreTrickUpdate`, once
    let mut trick_update = gathered.trick_update.or(carried.trick_update);
    // the steps' landing messages, older first, once (a paused frame leaves them to the next unpaused one)
    let mut lands = carried.lands;
    lands.extend(gathered.lands);
    // the step's geotag placements and pickups, once each
    let mut geotag_placements =
        crate::sfx_input::geotag_placements(ride.session, &mut sfx.placed_seen) + carried.placed;
    let mut geotag_pickups = crate::sfx_input::geotag_pickups(ride.session, &mut sfx.geotags_seen) + carried.geotags;
    let kind = crate::sfx_input::event_kind(ride.session);
    // the game's pause stops `BoarderAudio_Update` (0x83126290) and its messages but not the audio frame (0x8236E098 →
    // 0x83084DC0 → 0x83088418), whose clocks run on (`audio.md` §18.7)
    let paused = ride.hold;
    if !paused && sfx.paused_frames > 0 {
        info!(
            "sfx: the pause ended after {} audio frames: the boarder component's messages held, the audio frame (speech \
             clock {:.3} s) ran on",
            std::mem::take(&mut sfx.paused_frames),
            sfx.speech_time
        );
    }
    // the 3-D audio's listener: the game camera
    // The listener: the gameplay camera (a port change for mods: the first 3-D camera found was taken, and the menus'
    // 3-D rider's camera, or the icon studio's, could be it: far from the rider, the board's, grinds' and
    // every other placed sound faded out with the distance). The active camera the game's post runs on, else the
    // active one drawn first, else any.
    let listener = cameras
        .iter()
        .filter(|(_, c, _)| c.is_active)
        .min_by_key(|(_, c, post)| (!post, c.order))
        .or_else(|| cameras.iter().next());
    let camera = listener.map(|(t, _, _)| (t.translation().to_array(), (*t.forward()).to_array()));
    // the `Weather` audio component's message (0x83129278 → 0x2FC157EE): the WeatherManager as its last update (the
    // particles' manager update of the last frame) left it
    let weather = weather();
    let mut frames = Vec::new();
    while acc.0 >= FRAME_DT {
        acc.0 -= FRAME_DT;
        let ev = FrameEvents {
            rider_dead,
            ended_by_death: ended_by_death(ride.session),
            reverb_zones: reverb_zones(ride.session, ride.world),
            advise_zones: crate::sfx_input::advise_zones(ride.session, ride.world),
            sim_dt: ride.last_exec.map_or(ssx_physics::DT_TICKS, |e| e.dt) / ssx_physics::TICKS_PER_SECOND,
            ground_material: crate::sfx_input::ground_material(ride.state, ride.world, &sfx.objects),
            lands: if paused { Vec::new() } else { std::mem::take(&mut lands) },
        };
        rider_dead = false;
        let condition = lighting;
        let frame_vars = level_game_vars(ride, ui, condition, ev.sim_dt, &mut game_vars);
        // (a paused frame takes none: the pause holds the boarder component's messages, `audio.md` §18.7)
        let nis = if paused { Default::default() } else { intro_frames.pop_front().unwrap_or_default() };
        let (r, events) = match sfx.held.clone().filter(|_| paused) {
            Some(mut r) => {
                r.paused = true;
                sfx.paused_frames += 1;
                (r, Vec::new())
            }
            None => {
                let mut r = ride_audio(ride.state, ride.last_exec.map(|e| &e.rewind), ev, &mut sfx.track);
                r.trick_update = trick_update.take();
                let (state, inside) = sfx.intro.as_ref().map_or((0, false), |i| i.reported());
                let audio_type = sfx.intro.as_ref().map_or(0, |i| i.audio_type);
                (r.nis, r.inside_heli, r.nis_audio_type, r.kind) = (state, inside, audio_type, kind);
                r.eog = crate::sfx_input::end_of_game(ride.session);
                (r.time_dilating, r.time_dilation_state_one, r.time_dilation) = ride.session.executed_time_dilation();
                let mut events = Vec::new();
                for tag in ride.audio_tags_after(sfx.tags_through) {
                    if sfx.tag_log {
                        info!("anim tag {} (system {}, event {})", tag.name, tag.system, tag.event);
                    }
                    events.push(tag.name.clone());
                }
                sfx.tags_through = ride.steps;
                if sfx.tag_log {
                    for tag in &nis.tags {
                        info!("nis tag {tag} (the rider's AudioEventTag of the playing NIS scene)");
                    }
                }
                events.extend(nis.tags.iter().cloned());
                sfx.held = Some(r.clone());
                (r, events)
            }
        };
        sfx.speech_time += FRAME_DT;
        let step = speech_events.take().unwrap_or_default();
        let speech = SpeechIn::read(SpeechInputs {
            s: ride.state,
            world: ride.world,
            session: ride.session,
            step: &step,
            input: &sfx.track,
            r: &r,
            t: sfx.speech_time,
            reverse_camera,
            game_vars: &frame_vars,
            weather,
        });
        let foot = ride.state.foot.as_deref().map(|ft| crate::foot_sounds::FootFrame {
            feet: ft.walk.or(ft.left).map_or(ride.state.traj, |w| w.feet).to_array(),
            balls: ft.balls,
            rewinding: ride.rewinding,
        });
        frames.push(AudioFrame {
            r,
            paused,
            events,
            foot,
            placed: std::mem::take(&mut geotag_placements),
            geotags: std::mem::take(&mut geotag_pickups),
            race_start: step.race_start,
            speech,
            nis_message: nis.nis_message,
            generic: step.generic,
            heli: sfx.intro.as_ref().and_then(|i| i.heli()),
            camera,
            rider_position: ride.state.traj_cached.to_array(),
            rider_pose: RiderPose::of(ride.state),
            kind,
            time: sfx.speech_time,
            presentation: ride.session.presentation,
        });
    }
    sfx.carried = Carried {
        speech: speech_events,
        trick_update,
        rider_dead,
        lands,
        placed: geotag_placements,
        geotags: geotag_pickups,
        intro: intro_frames,
    };
    if loads.is_none() && !respawn && intro_load.is_none() && frames.is_empty() {
        return;
    }
    let (side, dt) = (sfx.side.clone(), time.delta_secs());
    game.post(move |m, back| {
        let start = std::time::Instant::now();
        let Some(engine) = m.sfx.as_mut() else { return };
        let Ok(mut side) = side.lock() else { return };
        let mut log = Lines::new();
        if let Some(l) = loads {
            l.apply(engine, &mut log);
        }
        if let Some(g) = generic {
            side.generic = g;
        }
        if respawn {
            side.respawn(engine);
        }
        if let Some((drop_warning, tutorial)) = intro_load {
            side.avalanche.drop_warning = drop_warning;
            engine.tutorial = tutorial;
        }
        let set_up = start.elapsed();
        // `SSX_SFX_PROFILE=1`: the frames' parts (controllers, speech, helicopter and 3-D), s
        let mut parts = [0.0f32; 3];
        let n = frames.len();
        for f in frames {
            side.frame(engine, f, &mut log, &mut parts);
        }
        let took = start.elapsed();
        if engine.mixer.graph.profiling() && took.as_secs_f32() > 0.02 {
            log.push((
                false,
                format!(
                    "sfx slow command: set-up {:.1} ms, {n} frames {:.1} ms (controllers {:.1}, speech {:.1}, \
                     helicopter and 3-D {:.1})",
                    set_up.as_secs_f32() * 1e3,
                    (took - set_up).as_secs_f32() * 1e3,
                    parts[0] * 1e3,
                    parts[1] * 1e3,
                    parts[2] * 1e3
                ),
            ));
        }
        side.report(engine, dt, &mut log);
        stats::command(start.elapsed().as_nanos() as u64);
        // (printed by the game thread under this module's target)
        back.reply(move |_| {
            for (warning, line) in log {
                if warning {
                    warn!("{line}");
                } else {
                    info!("{line}");
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::StepMessages;
    use crate::sfx_input::SpeechStep;

    fn race_start() -> Option<SpeechStep> {
        Some(SpeechStep { race_start: true, ..Default::default() })
    }

    /// A race start in the first of two steps run in one frame reaches the audio frame; a step is gathered once.
    #[test]
    fn every_step_of_a_frame_reaches_the_audio() {
        let mut m = StepMessages::default();
        let land = |v| Some(ssx_audio::sfx_game::LandMsg { speed_into_terrain: v, crashed: false });
        m.add(1, |_| race_start(), Some((1, 2)), land(0.25));
        m.add(2, |_| Some(SpeechStep::default()), None, land(0.5));
        let taken = m.take();
        assert!(taken.speech.is_some_and(|s| s.race_start));
        assert_eq!(taken.trick_update, Some((1, 2)));
        assert_eq!(taken.lands.iter().map(|l| l.speed_into_terrain).collect::<Vec<_>>(), [0.25, 0.5]);
        assert_eq!((taken.steps, m.through, m.steps), (2, 2, 0));
        assert!(m.speech.is_none() && m.trick_update.is_none() && m.lands.is_empty());
        m.add(2, |_| race_start(), None, land(0.75));
        let again = m.take();
        assert!(again.speech.is_none() && again.lands.is_empty());
    }

    /// Steps that went back (a respawn, the next ride) drop what the old ride left.
    #[test]
    fn a_respawn_starts_afresh() {
        let mut m = StepMessages::default();
        let land = Some(ssx_audio::sfx_game::LandMsg { speed_into_terrain: 0.25, crashed: false });
        m.add(10, |_| race_start(), Some((3, 4)), land);
        m.add(1, |_| Some(SpeechStep::default()), None, None);
        let taken = m.take();
        assert!(taken.speech.is_some_and(|s| !s.race_start));
        assert_eq!((taken.through, taken.trick_update), (1, None));
        assert!(taken.lands.is_empty());
    }
}
