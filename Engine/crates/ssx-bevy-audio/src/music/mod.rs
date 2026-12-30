//! The game's music (`Docs/research/audio.md` §6): on a Deadly Descent drop the Pathfinder project `ssxdd` driven by
//! the drop's script and the ride, else the licensed soundtrack's playlist, rendered into the music bus of the game's
//! output (the mixer thread's mix, reached through [`GameAudio`]'s commands, ahead of the [`device`]).
//! `SSX_MUSIC=off|dd|licensed`, `SSX_MUSIC_VOLUME`, `SSX_MUSIC_LOG=1`; off in `--screenshot` unless `SSX_MUSIC` asks.

use std::path::Path;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use ssx_audio::content::AudioScope;
use ssx_audio::music_script::{
    DdMusic, GameMusicState, ObjectiveScript, ScriptRunner, dd_script_name, track_drop_scripts,
};
use ssx_audio::musicbox::opener::OpenerChoice;
use ssx_audio::musicbox::{LicensedMusic, MusicBox, Playlist, RaceType, SongSwitches};
use ssx_audio::sfx::output::{MixQueue, Output, Scheduling, mix_queue};
pub use ssx_audio::sfx::output::{discard, stats};
use ssx_audio::sfx::{MusicSource, OutputMix};
use ssx_content::audio::opener::Marks;
// (the mixer thread sends the replies: a queue that never makes a thread wait for another's send)
use ssx_audio::content::AudioContent;
use ssx_audio::sfx_queue::{self, Receiver, Sender};

use crate::RideAudioView;

pub mod device;
pub mod frontend;
#[cfg(feature = "scripts")]
pub mod script_song;
// maps (M8b)
pub mod map;
// a ride's opener (round modopener1)
pub mod opener;

const RATE: u32 = ssx_audio::pathfinder::SAMPLE_RATE;

enum Engine {
    Dd(Box<DdMusic>),
    Licensed(Box<LicensedMusic>),
}

/// The level's music engine and what its per-frame driving keeps: the mixer thread's (locked only there, by the bus's
/// render and by the game's commands).
struct Shared {
    engine: Engine,
    volume: f32,
    /// The level's own engine while a client script's song (`playMusic`) plays in its place.
    #[cfg(feature = "scripts")]
    level: Option<Engine>,
    /// The drop's objective script (a restart runs it again) and, after a respawn, the module's stop countdown (s).
    script: Option<ObjectiveScript>,
    restart_in: Option<f32>,
    /// The runtime's log lines already printed.
    log_from: usize,
}

/// The music bus's source in the mix: renders the engine at 44.1 kHz.
struct MusicBus {
    shared: Arc<Mutex<Shared>>,
    /// A client script's song held the bus at its last render (read under the render's own lock, so the output
    /// asks without locking again: [`MusicSource::script_song`]).
    script_song: bool,
    /// The scripts' music player, and whether the level's music is a Deadly Descent's score (which holds its song).
    #[cfg(feature = "scripts")]
    player: script_song::ScriptSlot,
    #[cfg(feature = "scripts")]
    dd: bool,
    /// The packages' songs of the last render, for the voice of their own (empty: none).
    #[cfg(feature = "scripts")]
    songs: Vec<f32>,
}

impl MusicSource for MusicBus {
    fn render(&mut self, out: &mut [f32]) {
        #[cfg(feature = "scripts")]
        {
            let slot = self.player.clone();
            let held = self.dd;
            // (a ride's opener waits on a script's song: round modopener1)
            let holds = !held && script_song::holds(&slot, script_song::Owner::Level);
            let mut songs = std::mem::take(&mut self.songs);
            songs.clear();
            songs.resize(out.len(), 0.0);
            let had = script_song::render_bus(&slot, script_song::Owner::Level, held, out, &mut songs, &mut |o, s| {
                self.render_game(o, s, holds)
            });
            self.script_song |= had;
            if !self.script_song {
                songs.clear();
            }
            self.songs = songs;
        }
        #[cfg(not(feature = "scripts"))]
        self.render_game(out, &mut [], false);
    }

    #[cfg(feature = "scripts")]
    fn render_script(&mut self, out: &mut [f32]) {
        script_song::hand_over(&mut self.songs, out);
    }

    #[cfg(feature = "scripts")]
    fn script_part(&self) -> bool {
        !self.songs.is_empty()
            || self.shared.lock().is_ok_and(|s| s.level.is_some())
            || (!self.dd && script_song::waits(&self.player, script_song::Owner::Level))
    }

    /// A Deadly Descent's score (Pathfinder's voices send into `Pathfinder_BUS`, 0x835CC738): never under a script's
    /// song, which waits while the score has the bus (`script_song::render_bus`'s `held`).
    fn render_pathfinder(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let Ok(mut s) = self.shared.lock() else { return };
        let volume = s.volume;
        if let Engine::Dd(dd) = &mut s.engine {
            dd.music.render(out);
            for x in out {
                *x *= volume;
            }
        }
    }

    /// A licensed song's stop at the level's end has faded out: the output drops the bus. A script's song that ended
    /// gives the level's own music back instead.
    fn finished(&self) -> bool {
        self.finished_game()
    }

    fn script_song(&self) -> bool {
        self.script_song
    }
}

impl MusicBus {
    /// The level's own MusicBox music into `out`, or a level-1 script's song in its place into `songs` (the packages'
    /// songs, silent so far); a Deadly Descent's score is [`MusicSource::render_pathfinder`]'s. `script_holds`: a
    /// script's song (API level 2) holds the bus.
    fn render_game(&mut self, out: &mut [f32], songs: &mut [f32], script_holds: bool) {
        out.fill(0.0);
        let Ok(mut s) = self.shared.lock() else { return };
        #[cfg(feature = "scripts")]
        {
            self.script_song = s.level.is_some();
        }
        let out = if self.script_song { songs } else { out };
        let volume = s.volume;
        // the licensed stream through `MusicSubmix`, held at 0.5 (`MUSIC_SUBMIX_LEVEL`: 0x830A4F20, 0x830A1178)
        if let Engine::Licensed(lm) = &mut s.engine {
            lm.set_script_holds(script_holds);
            lm.render(out, ssx_audio::musicbox::MUSIC_SUBMIX_LEVEL);
            for x in out {
                *x *= volume;
            }
        }
    }

    fn finished_game(&self) -> bool {
        let Ok(s) = self.shared.lock() else { return true };
        #[cfg(feature = "scripts")]
        let mut s = s;
        let done = match &s.engine {
            Engine::Dd(_) => true,
            Engine::Licensed(lm) => lm.finished(),
        };
        #[cfg(feature = "scripts")]
        if done && let Some(level) = s.level.take() {
            s.engine = level;
            return false;
        }
        done
    }
}

/// The game's audio output shared by the music and the SFX: the mixer thread owns the mix ([`OutputMix`]) and renders it
/// a mixer frame at a time; the game thread reaches it only through commands ([`GameAudio::post`]).
#[derive(Resource, Clone)]
pub struct GameAudio {
    queue: MixQueue,
    back: Back,
    /// The scripts' music player's mixer side (the buses render its song over the game's music).
    #[cfg(feature = "scripts")]
    pub player: script_song::Player,
}

impl GameAudio {
    /// Queues `f` for the mixer thread's next frame (the game's call queued, 0x82A48C48, and applied at the mixer
    /// step's drain, 0x82A3EE48): nothing the mixer takes is held by the game thread meanwhile. What `f` has to tell
    /// the game goes back through [`Back`]. False when no mixer thread runs (the game is silent): `f` is dropped.
    pub fn post<F: FnOnce(&mut OutputMix, &Back) + Send + 'static>(&self, f: F) -> bool {
        self.post_as(std::any::type_name::<F>(), f)
    }

    /// [`GameAudio::post`] with the command's kind given (the closure a wrapper's caller wrote), for the drain's record.
    pub fn post_as(&self, kind: &'static str, f: impl FnOnce(&mut OutputMix, &Back) + Send + 'static) -> bool {
        let back = self.back.clone();
        self.queue.post_as(kind, move |m| f(m, &back))
    }

    /// An output no mixer renders: its commands are dropped (the script host's tests, feature `testkit`).
    #[cfg(all(feature = "testkit", feature = "scripts"))]
    pub fn silent() -> Self {
        Self { queue: mix_queue().0, back: Back(sfx_queue::queue().0), player: script_song::Player::new() }
    }
}

/// What a command reports to the game thread: run there in the next frame's [`apply_replies`].
pub type Reply = Box<dyn FnOnce(&mut World) + Send>;

/// A command's way back to the game thread (its log lines, the values the game reads of the audio).
#[derive(Clone)]
pub struct Back(Sender<Reply>);

impl Back {
    pub fn reply(&self, f: impl FnOnce(&mut World) + Send + 'static) {
        // (a game that is gone takes no replies)
        let _ = self.0.send(Box::new(f));
    }
}

/// A log line from a command (`back_log!(back, info, "…", …)`): formatted on the mixer thread, printed by the game
/// thread under the target of the module that names it (the mixer thread writes no log). Exported at the crate's root:
/// the shell's content reload logs through it too (pull request #185).
#[macro_export]
macro_rules! back_log {
    ($back:expr, $level:ident, $($arg:tt)*) => {{
        let line = format!($($arg)*);
        $back.reply(move |_| bevy::log::$level!("{line}"));
    }};
}

/// The commands' replies, taken by the game thread every frame.
#[derive(Resource)]
struct AudioReplies(Mutex<Receiver<Reply>>);

/// Runs the replies the mixer thread's commands sent since the last frame, oldest first.
fn apply_replies(world: &mut World) {
    let replies: Vec<Reply> = world
        .get_resource::<AudioReplies>()
        .and_then(|r| r.0.lock().ok().map(|mut rx| rx.try_iter().collect()))
        .unwrap_or_default();
    for r in replies {
        r(world);
    }
}

/// The shared output, created on first use: the mixer thread, and the sound device at startup.
pub fn output(app: &mut App) -> GameAudio {
    if let Some(g) = app.world().get_resource::<GameAudio>() {
        return g.clone();
    }
    let (queue, inbox) = mix_queue();
    let (tx, rx) = sfx_queue::queue();
    let g = GameAudio {
        queue,
        back: Back(tx),
        #[cfg(feature = "scripts")]
        player: script_song::Player::new(),
    };
    app.insert_resource(g.clone()).insert_resource(AudioReplies(Mutex::new(rx))).add_systems(First, apply_replies);
    match Output::start(OutputMix::new(None, RATE, None), inbox, None, Scheduling::Audio) {
        Ok(output) => {
            app.add_systems(Startup, move |mut commands: Commands| {
                commands.insert_resource(device::AudioDevice::start(output.clone()));
            })
            .add_systems(Update, device::watch.run_if(resource_exists::<device::AudioDevice>));
        }
        Err(e) => error!("audio: no mixer thread ({e}): the game runs silent"),
    }
    g
}

/// The game thread's side of a level's music ([`start_level`] / [`end_level`]).
#[derive(Resource)]
pub struct Music {
    /// The engine (the mixer thread's: reached in the commands queued on `game`).
    shared: Arc<Mutex<Shared>>,
    game: GameAudio,
    /// The engine is Pathfinder (a Deadly Descent drop): the only one with per-frame work here.
    dd: bool,
    /// The ride's step count last frame (a drop = a respawn).
    last_steps: u64,
    /// The event set-up message has armed the remix's race events (once per level, again after a respawn).
    set_up: bool,
    verbose: bool,
    /// Where the level's music is decided (packages' music, `--mod-dev`'s re-apply) and its race type.
    scope: AudioScope,
    race: Option<RaceType>,
}

#[cfg(feature = "scripts")]
impl Music {
    /// A client script's `playMusic` (M7b): the level's licensed music is replaced at once by `song` (a MusicBox
    /// `PlaySong` player of one song) and comes back where it was when the song ends or [`Music::end_script_song`];
    /// refused on a Deadly Descent (its music is the drop's Pathfinder score, which the game drives).
    pub fn play_script_song(&self, song: LicensedMusic) -> Result<(), &'static str> {
        if self.dd {
            return Err("a Deadly Descent's music is its Pathfinder score");
        }
        let shared = self.shared.clone();
        let posted = self.game.post(move |_, _| {
            let Ok(mut shared) = shared.lock() else { return };
            let old = std::mem::replace(&mut shared.engine, Engine::Licensed(Box::new(song)));
            // the level's own engine is kept once (a second song replaces the first script song)
            match shared.level {
                None => shared.level = Some(old),
                Some(_) => discard(old),
            }
        });
        if posted { Ok(()) } else { Err("the game's audio does not run") }
    }

    /// The scripts' song stops and the level's own music comes back (a session holds the scripts, their host is gone).
    pub fn end_script_song(&self) {
        let shared = self.shared.clone();
        self.game.post(move |_, _| {
            if let Ok(mut shared) = shared.lock()
                && let Some(level) = shared.level.take()
            {
                discard(std::mem::replace(&mut shared.engine, level));
            }
        });
    }

    /// The level's music scope (the packages' songs it takes).
    pub fn scope(&self) -> &AudioScope {
        &self.scope
    }
}

/// The ride's drop (`ge_drop` key) for the audio (the speech's drop variables).
#[derive(Resource, Clone, Copy)]
pub struct AudioDrop(pub Option<u32>);

/// The level's remix race event type as the music host sets it in the mix (0x830DE8E8: 3 a Deadly Descent), for the
/// SFX's start on the game thread.
#[derive(Resource, Clone, Copy)]
pub struct RemixEventType(pub i32);

/// A level's music, loaded off the main thread: the engine and the remix race event type.
pub struct MusicLevel {
    engine: Engine,
    script: Option<ObjectiveScript>,
    label: String,
    remix_type: i32,
    volume: f32,
    verbose: bool,
    scope: AudioScope,
    race: Option<RaceType>,
}

/// The loader's result: the engine, the script, the label, the remix type, the scope and race type.
type Loaded = (Engine, Option<ObjectiveScript>, String, i32, AudioScope, Option<RaceType>);

/// Registers the music once at app build, without data: the shared output; the per-frame driver ([`drive_music`])
/// reads the ride, the world's, and is the shell's system (`audio_bridge`, registered beside this).
pub fn register(app: &mut App) {
    output(app);
    if app.world().contains_resource::<MusicRegistered>() {
        return;
    }
    app.insert_resource(MusicRegistered);
}

#[derive(Resource)]
struct MusicRegistered;

/// Loads the music of `track` off the main thread for the event `SSX_RIDE_EVENT` picks (the viewer's ride).
pub fn load_level(big_root: Option<&Path>, track: &str, drop_key: Option<u32>, screenshot: bool) -> Option<MusicLevel> {
    load_level_event(big_root, track, drop_key, Launched::default(), &SongSwitches::default(), None, screenshot)
}

/// The launched event a level's music is for: the `ui_drop`'s key (`None`: `SSX_RIDE_EVENT`'s choice) and, for a drop
/// the QuickTrack screen made (modscreens1) or a live event's generated drop (rntwinride1), the drop, whose event no
/// vault holds.
#[derive(Clone, Debug, Default)]
pub struct Launched {
    pub event_key: Option<u32>,
    pub quick_select: Option<ssx_assets::career::quick_select::QuickSelectDrop>,
    pub generated: Option<ssx_assets::career::generated::GeneratedDrop>,
}

/// Loads the music of `track` for the launched event ([`Launched`]) off the main thread; `song_flags`: the player's
/// music menu switches the MusicBox's songs take (the disc's `InGameMusic` flags and the package songs'); `openers`:
/// the profile's opener marks (`opener::marks`; `None`: no opener plays, a ride without a profile).
pub fn load_level_event(
    big_root: Option<&Path>,
    track: &str,
    drop_key: Option<u32>,
    launched: Launched,
    song_flags: &SongSwitches,
    openers: Option<Marks>,
    screenshot: bool,
) -> Option<MusicLevel> {
    let mode = std::env::var("SSX_MUSIC").unwrap_or_default().to_ascii_lowercase();
    if matches!(mode.as_str(), "off" | "0" | "false") || (screenshot && mode.is_empty()) {
        return None;
    }
    let Some(big_root) = big_root else {
        ssx_core::eprintln!("warning: music unavailable: no extracted archive root");
        return None;
    };
    let volume = std::env::var("SSX_MUSIC_VOLUME").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32).clamp(0.0, 1.0);
    match load(big_root, track, drop_key, launched, song_flags, openers, &mode) {
        Ok((engine, script, label, remix_type, scope, race)) => {
            let verbose = std::env::var("SSX_MUSIC_LOG").is_ok_and(|v| v == "1");
            Some(MusicLevel { engine, script, label, remix_type, volume, verbose, scope, race })
        }
        Err(e) => {
            ssx_core::eprintln!("warning: music unavailable: {e:#}");
            None
        }
    }
}

impl MusicLevel {
    /// The [`RemixEventType`] [`start_level`] gives the world for `level`: its remix type where the app has the audio
    /// output ([`GameAudio`]), else none.
    pub fn remix_event_type(level: Option<&MusicLevel>, world: &World) -> Option<i32> {
        level.filter(|_| world.contains_resource::<GameAudio>()).map(|l| l.remix_type)
    }
}

/// Starts a level's music on the main thread: [`AudioDrop`], [`Music`], the bus plugged into [`GameAudio`].
pub fn start_level(world: &mut World, level: Option<MusicLevel>, drop_key: Option<u32>) {
    world.insert_resource(AudioDrop(drop_key));
    let Some(l) = level else { return };
    let Some(game) = world.get_resource::<GameAudio>().cloned() else { return };
    ssx_core::eprintln!("music: {}", l.label);
    let dd = matches!(l.engine, Engine::Dd(_));
    let shared = Arc::new(Mutex::new(Shared {
        engine: l.engine,
        volume: l.volume,
        #[cfg(feature = "scripts")]
        level: None,
        script: l.script,
        restart_in: None,
        log_from: 0,
    }));
    let bus = MusicBus {
        shared: shared.clone(),
        script_song: false,
        #[cfg(feature = "scripts")]
        player: game.player.slot.clone(),
        #[cfg(feature = "scripts")]
        dd,
        #[cfg(feature = "scripts")]
        songs: Vec::new(),
    };
    let remix_type = l.remix_type;
    #[cfg(feature = "scripts")]
    let player = game.player.clone();
    game.post(move |m, _| {
        #[cfg(feature = "scripts")]
        player.own(script_song::Owner::Level);
        discard(m.music.replace(Box::new(bus)));
        (m.remix_event_type, m.swapped) = (remix_type, true);
    });
    world.insert_resource(RemixEventType(remix_type));
    world.insert_resource(Music {
        dd,
        shared,
        game,
        last_steps: 0,
        set_up: false,
        verbose: l.verbose,
        scope: l.scope,
        race: l.race,
    });
}

/// Ends a level's music: the music controller's level end (0x830A0638: the licensed song stops over 1 s); with the
/// front end's audio the bus stays until the front end's music takes its place.
pub fn end_level(world: &mut World) {
    if let Some(music) = world.get_resource::<Music>() {
        let shared = music.shared.clone();
        music.game.post(move |_, _| {
            if let Ok(mut shared) = shared.lock()
                && let Engine::Licensed(lm) = &mut shared.engine
            {
                lm.level_end();
            }
        });
    }
    if !world.contains_resource::<frontend::FrontEndAudio>()
        && let Some(g) = world.get_resource::<GameAudio>()
    {
        #[cfg(feature = "scripts")]
        let player = g.player.clone();
        g.post(move |m, _| {
            #[cfg(feature = "scripts")]
            player.own(script_song::Owner::None);
            discard(m.music.take());
            m.remix_event_type = 1;
        });
    }
    world.remove_resource::<Music>();
    world.remove_resource::<AudioDrop>();
    world.remove_resource::<RemixEventType>();
}

/// Sets up the music for `track` in one go (`--ride`, `--screenshot`); fails soft. The frame's system is the shell's
/// (`audio_bridge::register`).
pub fn insert(app: &mut App, big_root: Option<&Path>, track: &str, drop_key: Option<u32>, screenshot: bool) {
    let level = load_level(big_root, track, drop_key, screenshot);
    if level.is_some() {
        register(app);
    }
    start_level(app.world_mut(), level, drop_key);
}

/// Picks and loads the music of the drop and the remix's race event
/// type (0x830DE8E8: DD 3, Race 1, Trick 0, Survive 2).
fn load(
    big_root: &Path,
    track: &str,
    drop_key: Option<u32>,
    Launched { event_key, quick_select, generated }: Launched,
    song_flags: &SongSwitches,
    openers: Option<Marks>,
    mode: &str,
) -> anyhow::Result<Loaded> {
    let drops = track_drop_scripts(big_root, track).unwrap_or_default();
    let mut events = drop_key.and_then(|k| ssx_physics::spawn::load_drop_events(big_root, track, k).ok()).map(|e| e.0);
    // a drop the QuickTrack screen made: its event beside the drop's own (modscreens1)
    if let Some(qs) = &quick_select {
        let def = ssx_physics::spawn::quick_select_event(big_root, track, qs)?;
        events.get_or_insert_with(Vec::new).push(def);
    }
    // a live event's generated drop: its event beside the drop's own (rntwinride1)
    if let Some(g) = &generated {
        let def = ssx_physics::spawn::generated_event(big_root, track, g)?;
        events.get_or_insert_with(Vec::new).push(def);
    }
    // the launched event's own scripts and kind decide (the game info block of the selected `ui_drop`, 0x830A4030)
    let launched = event_key.and_then(|k| events.as_ref()?.iter().find(|e| e.key == k).cloned());
    let dd = match &launched {
        // `EventDef::scripts` carry their `.lua`; `ObjectiveScript::load` takes the stem
        Some(d) => d.scripts.iter().find(|s| s.starts_with("eventtype_dd_")).map(|script| {
            let chapter =
                d.name.strip_prefix("chapter_").and_then(|r| r.split('_').next()).and_then(|n| n.parse().ok());
            (script.strip_suffix(".lua").unwrap_or(script).to_string(), chapter)
        }),
        // the selected drop's script; without one any DD drop of the track
        None => {
            dd_script_name(&drops, drop_key).or_else(|| dd_script_name(&drops, None).filter(|_| drop_key.is_none()))
        }
    };
    let dd = match mode {
        "licensed" => None,
        "dd" => dd.or_else(|| dd_script_name(&drops, None)),
        _ => dd,
    };
    // packages' music (modding M5): empty without a package that provides music
    let scope = AudioScope::Level { drop: launched.as_ref().map(|d| d.name.to_ascii_lowercase()) };
    let plan = ssx_assets::content::GameContent::of(big_root).music_plan(&scope);
    if let Some((name, chapter)) = dd {
        let script = ObjectiveScript::load(big_root, &name)?;
        let label =
            format!("Deadly Descent ({name}, song {:?}, chapter {chapter:?}) — Pathfinder ssxdd", script.song());
        let mut dd = DdMusic::load(big_root, script.clone(), chapter)?;
        if !plan.music.is_empty() {
            let mut log = Vec::new();
            ssx_audio::content::apply::apply_project(&mut dd.music, "ssxdd", &plan.music, &mut log);
            log.iter().for_each(|l| ssx_core::eprintln!("{l}"));
        }
        return Ok((Engine::Dd(Box::new(dd)), Some(script), label, 3, scope, None));
    }
    // the launched event (a key not on the drop: none), else the drop's event the asset viewer's ride takes
    let def = ssx_physics::event::level_event(
        events.as_deref().unwrap_or_default(),
        event_key,
        ssx_bevy_core::ride_shared::viewer_event_choice,
    )
    .cloned();
    let event = def.as_ref().map_or_else(|| "no event".to_string(), |d| d.name.clone());
    let kind = def.as_ref().map_or(6, |d| d.event_type.map_or(6, |t| ssx_audio::sfx_game::event_kind(t as u32)));
    let race = def.as_ref().and_then(|d| RaceType::from_event(d.key, kind));
    // a ride of kind 6 (no event) has the songs mask 8, which no song
    // has: no music (0x830A5C50 → 0x8310BD38; audio.md §6.8). The remix's type is the event kind's, the tutorials'
    // included (0x830DE8E8).
    let remix_type = ssx_audio::sfx_game::race_event_type(kind);
    let mut mb = MusicBox::load(big_root)?;
    mb.apply_switches(song_flags);
    if !plan.music.is_empty() {
        mb.add_packages(&plan.music);
    }
    let off = song_flags.off();
    // the game's pick (`LicensedMusic::game`, audio.md §6.8)
    let (engine, label) = match race {
        Some(r) => {
            let mut lm = LicensedMusic::game(mb, r);
            // (a ride's opener, round modopener1: none without a package song that has one)
            if let Some(marks) = openers {
                lm = lm.with_opener(OpenerChoice { marks, map: None }, Some(r));
            }
            let n = LicensedMusic::candidates(&lm.mb, r).iter().filter(|(_, w)| *w > 1).count();
            let seed = ssx_audio::musicbox::session().lock().map_or(0, |s| s.seed());
            (
                lm,
                format!("licensed soundtrack ({event} → {r:?}, {n} songs weighed; {off} switched off; seed {seed:#x})"),
            )
        }
        None => (
            LicensedMusic::new(mb, Playlist { ids: Vec::new(), next: 0 }),
            format!("no music ({event}: songs mask 8, no song; no custom playlist)"),
        ),
    };
    Ok((Engine::Licensed(Box::new(engine)), None, label, remix_type, scope, race))
}

/// A package edit's music for a running level (`--mod-dev`), made on a worker: the scope's plan again and, on a
/// Deadly Descent, the project's replacements decoded.
pub struct MusicReload {
    plan: Arc<ssx_audio::content::MusicDecision>,
    score: Option<anyhow::Result<ssx_audio::score::ScorePlayer>>,
    tracks: Vec<(usize, anyhow::Result<ssx_audio::track_override::TrackOverride>)>,
}

impl Music {
    /// A Restart Drop: the licensed music's level end and event set-up again (`LicensedMusic::restart`); a Deadly
    /// Descent's score stops through the ride's respawn ([`drive_music`]). Queued before the port's pause end at the
    /// restart, as the console's level end runs with the MusicBox still paused (`Docs/research/audio.md` §30.2).
    pub fn restart(&self) {
        if self.dd {
            return;
        }
        let shared = self.shared.clone();
        self.game.post(move |_, _| {
            if let Ok(mut shared) = shared.lock()
                && let Engine::Licensed(lm) = &mut shared.engine
            {
                lm.restart();
            }
        });
    }

    /// What a reload of this level's music needs: its scope and whether it plays Pathfinder.
    pub fn reload_inputs(&self) -> (AudioScope, bool) {
        (self.scope.clone(), self.dd)
    }

    /// The level's music decided and decoded again for the content's current generation (a worker's).
    pub fn prepare_reload(big_root: &Path, scope: &AudioScope, dd: bool) -> MusicReload {
        let plan = ssx_assets::content::GameContent::of(big_root).music_plan(scope);
        let (mut score, mut tracks) = (None, Vec::new());
        if dd {
            use ssx_audio::content::apply;
            score = plan.music.scores.get("ssxdd").map(|t| apply::score(t).map_err(anyhow::Error::msg));
            for ((p, track), t) in &plan.music.tracks {
                if p == "ssxdd" {
                    tracks.push((*track, apply::track_override(t).map_err(anyhow::Error::msg)));
                }
            }
        }
        MusicReload { plan, score, tracks }
    }

    /// Puts a prepared reload into the playing music (a command): the replacements as the package has them now; one
    /// that failed keeps the project's own, with its reason.
    pub fn apply_reload(&self, r: MusicReload) {
        let (shared, race, summary) = (self.shared.clone(), self.race, r.plan.summary(&self.scope));
        self.game.post(move |_, back| {
            let Ok(mut shared) = shared.lock() else { return };
            match &mut shared.engine {
                Engine::Dd(dd) => {
                    dd.music.clear_packages();
                    match r.score {
                        Some(Ok(s)) => dd.music.set_score(s, "the package's score (reloaded)"),
                        Some(Err(e)) => {
                            back_log!(back, warn, "mod-dev: the score not used: {e:#}; the project's own plays")
                        }
                        None => {}
                    }
                    for (track, o) in r.tracks {
                        match o {
                            Ok(o) if dd.music.rt.score.is_none() => dd.music.set_track_override(track, o),
                            Ok(_) => {}
                            Err(e) => back_log!(
                                back,
                                warn,
                                "mod-dev: track {track} not replaced: {e:#}; the project's own plays"
                            ),
                        }
                    }
                }
                Engine::Licensed(lm) => lm.replace_packages(&r.plan.music, race),
            }
            back_log!(back, info, "mod-dev: the level's music re-applied ({summary})");
        });
    }
}

/// The game state the scripts read, from the ride.
fn game_state(ride: Option<&RideAudioView>) -> GameMusicState {
    ride.map_or_else(GameMusicState::default, |r| crate::sfx_input::music_state(r.state, r.session, r.rewind_backwards))
}

/// The rate the objectives run at: per simulation step; the module
/// runs `MODULE_FRAMES_PER_STEP` times per step (0x830CCF58).
const LOGIC_DT: f32 = 1.0 / 30.0;

#[derive(Default)]
struct Accum(f32);

/// What the music's frame reads and keeps ([`drive_music`]): the clock, the music, the front end's audio.
#[derive(bevy::ecs::system::SystemParam)]
pub struct MusicFrame<'w, 's> {
    time: Res<'w, Time>,
    music: ResMut<'w, Music>,
    fe: Option<Res<'w, frontend::FrontEndAudio>>,
    acc: Local<'s, Accum>,
}

/// Per frame: the ride's state to the scripts / module at 30 Hz (a command on the engine); a respawn stops the music
/// like a restart.
/// The shell's system hands the ride over (`audio_bridge`; the ride is the world's, above this crate).
pub fn drive_music(ride: Option<&RideAudioView>, frame: MusicFrame) {
    let MusicFrame { time, mut music, fe, mut acc } = frame;
    let mut gs = game_state(ride);
    if let Some(fe) = fe {
        // with the front end the race flow's state message carries them (0x82511C58): +0x20 restart stage, +0x10 result
        let m = fe.state();
        (gs.race_started, gs.result) = (m.restart, m.result);
    }
    let steps = ride.as_ref().map_or(0, |r| r.steps);
    let respawned = steps < music.last_steps;
    // the event set-up message 0xB4E7A07E arms the remix's race events (0x830DE8E8) in the audio's first update of the
    // level, the update in which the trigger module arms `trigger_INTRO` from the same message (the speech's
    // `event_setup`, `sfx_input`): the first frame with the level's ride, held for the level's load or not, and a
    // respawn's (`audio.md` §38.16: Xenia's `music_race_event` 1.0 s and `trigger_INTRO` 6.0 s after one moment, the
    // world's first update 1.9–2.1 s after it)
    let setup = ride.is_some() && (!music.set_up || respawned);
    music.set_up |= setup;
    music.last_steps = steps;
    acc.0 += time.delta_secs();
    let shared = music.shared.clone();
    if !music.dd {
        if setup {
            music.game.post(move |_, _| {
                if let Ok(mut shared) = shared.lock()
                    && let Engine::Licensed(lm) = &mut shared.engine
                {
                    lm.event_setup();
                }
            });
        }
        return;
    }
    let mut frames = 0u32;
    while acc.0 >= LOGIC_DT {
        acc.0 -= LOGIC_DT;
        frames += 1;
    }
    if frames == 0 && !respawned {
        return;
    }
    let verbose = music.verbose;
    music.game.post(move |_, back| {
        let Ok(mut shared) = shared.lock() else { return };
        let Shared { engine, script, restart_in, log_from, .. } = &mut *shared;
        let Engine::Dd(dd) = engine else { return };
        if respawned {
            // TODO(guess): a respawn = an event restart: the module's stop (vtable +0x20) and the objectives rerun; settle: the restart menu's code (the callers of +0x1C / +0x20).
            dd.module.stop(&mut dd.music.rt);
            *restart_in = Some(dd.module.stop_frames.max(1) as f32 * ssx_audio::sfx::UPDATE_PERIOD);
        }
        for _ in 0..frames {
            match restart_in.as_mut() {
                Some(t) => {
                    for _ in 0..ssx_audio::music_script::MODULE_FRAMES_PER_STEP {
                        dd.module.frame(&mut dd.music.rt);
                    }
                    *t -= LOGIC_DT;
                    if *t <= 0.0 {
                        *restart_in = None;
                        if let Some(script) = script {
                            dd.runner = ScriptRunner::new(script.clone());
                        }
                    }
                }
                None => dd.update(LOGIC_DT, &gs),
            }
        }
        let log = &dd.music.rt.log;
        for l in &log[(*log_from).min(log.len())..] {
            let segment = l.text.contains(" queue n") || l.text.contains(" play n");
            if verbose || !segment {
                back_log!(back, info, "music {:>8.3} s  {}", l.ms as f32 / 1000.0, l.text);
            }
        }
        // keep the log short: the runtime appends forever
        if log.len() > 4096 {
            dd.music.rt.log.drain(..2048);
        }
        *log_from = dd.music.rt.log.len();
    });
}
