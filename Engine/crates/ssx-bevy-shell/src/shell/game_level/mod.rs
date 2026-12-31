//! The level's game side in the one-window shell: the drop ridden under the game's HUD, the pad during the level, the
//! geotags paid at the pickup, the results posted, the UI camera over the 3-D view (`Docs/architecture/game-shell.md`
//! §2).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bevy::camera::Hdr;
use bevy::prelude::{
    App, ButtonInput, Commands, DetectChangesMut, Entity, FixedUpdate, Has, IntoScheduleConfigs, KeyCode, Msaa, Mut,
    PostUpdate, Query, ResMut, Resource, Update, With, Without, World, info, resource_exists, warn,
};
use bevy::ui::IsDefaultUiCamera;
use ssx_bevy_core::world_bridge::CameraTypeLink;
use ssx_formats::csvdb::Geotag;
use ssx_physics::event::EventResult;
use ssx_ui::game::fe::Launch;
use ssx_ui::game::fe::host::Step;
use ssx_ui::game::fe::pause::GameRequest;
use ssx_ui::game::feed::HudFeed;

use crate::shell::game_mode::GameUiRes;
use ssx_bevy_core::ride_shared::RideStepSet;
use ssx_bevy_world::camera::FlyCam;
use ssx_bevy_world::ride::Ride;

mod frame;
mod live_ride;
mod online;
mod pause;
// the photo camera (modcam1)
mod photo;
mod prompt_player;
mod results;
mod step;
// a Global Event's watcher: RiderNet's, so with `net` (`ssx-ridernet-game`, `ssx-ui`'s session screens)
#[cfg(feature = "net")]
mod watch;

pub use frame::level_frame;
pub use pause::pause_frame;
pub use photo::photo_frame;
pub use results::stats_from_ride;
pub use step::nis_state;
use step::{feed_step, prompt_step};

/// What the shell hands the level's game side: the launch and the test options.
pub struct LevelOptions {
    pub launch: Launch,
    /// The persistent stats the profile models itself, by key (`ssx_ui::game::stats`).
    pub stat_names: std::sync::Arc<std::collections::BTreeMap<u32, String>>,
    pub big_root: PathBuf,
    pub shots: Vec<(f32, PathBuf)>,
    pub stop_after: Option<f32>,
    pub script: String,
    pub shot_dir: PathBuf,
    pub debug_hud: bool,
    /// `--autoplay`: the scripted player also answers a tutorial popup.
    pub autoplay: bool,
    pub follow_prompts: bool,
    /// `--ride-win S`: a ride without a result after S ride seconds ends won (`ssx_ui::game::fe::host::forced_win`).
    pub win_after: Option<f32>,
}

/// The game side's data, loaded with the level off the main thread.
pub struct LevelLoad {
    opts: LevelOptions,
    rivals: ssx_ui::game::ride::DropRivals,
    /// The rival ghosts' racers' idles (`ssx_ui::game::ride::rival_idles`), in `rivals`' replays' order.
    rival_idles: Vec<ssx_physics::session::bots::StartIdle>,
    geotags: Vec<Geotag>,
    script: Vec<(f64, Step)>,
    /// The event's `ghostdb.csv` values (every starting index), for `--ride-win`'s result.
    rival_values: Vec<u32>,
    /// `ssx_ui::game::ride::bot_scores`: `Results_BotScore`'s list.
    bot_scores: Vec<u32>,
    /// The HUD's (Super) Tricky warning time (`ssx_ui::game::feed::tricky_warn_ticks`).
    tricky_warn: f32,
}

impl LevelLoad {
    pub fn load(opts: LevelOptions, data: &crate::shell::level::LevelData) -> Result<LevelLoad> {
        let def = data
            .ride
            .as_ref()
            // maps (M8b): a map's ride is no event of the disc (no rivals, ghosts or bots)
            .filter(|_| opts.launch.map.is_none())
            .and_then(|r| r.ride().world().events.iter().find(|e| e.key == opts.launch.drop).cloned());
        let mut rivals = ssx_ui::game::ride::drop_rivals(&opts.big_root, def.as_ref());
        let rival_idles = match data.ride.as_ref().map(|r| r.ride()) {
            Some(ride) => {
                let race = ride.session.bots.as_ref().and_then(|b| b.idles.as_deref());
                ssx_ui::game::ride::rival_idles(&opts.big_root, ride.racer_level(), def.as_ref(), &mut rivals, race)
            }
            None => Vec::new(),
        };
        for p in &rivals.problems {
            warn!("level: {p}");
        }
        // maps (M8b): a map's ride has no geotags (a drop's are its event's)
        let geotags = if opts.launch.map.is_some() {
            Vec::new()
        } else {
            match ssx_assets::track_objects::geotags::load_rows(&opts.big_root, &opts.launch.track) {
                Ok(rows) => rows.unwrap_or_default(),
                Err(e) => {
                    warn!("level: the geotags of {} did not load: {e:#}", opts.launch.track);
                    Vec::new()
                }
            }
        };
        let script = ssx_ui::game::fe::host::parse_script(&opts.script).context("the level's script")?;
        let tricky_warn = ssx_ui::game::feed::tricky_warn_ticks(&opts.big_root).context("fe_trickhud")?;
        let rival_values = def.as_ref().map_or_else(Vec::new, |d| d.rivals.iter().map(|r| r.value()).collect());
        let bot_scores = match (def.as_ref(), data.ride.as_ref()) {
            (Some(d), Some(r)) => ssx_ui::game::ride::bot_scores(d, r.ride().session.bots.as_ref()),
            _ => Vec::new(),
        };
        Ok(LevelLoad { opts, rivals, rival_idles, geotags, script, rival_values, bot_scores, tricky_warn })
    }
}

#[cfg(feature = "scripts")]
impl LevelGame {
    /// What the client scripts read of the level (`ssx-bevy-script`): the HUD's feed and the launch.
    pub fn script_view(&self) -> (&HudFeed, &Launch) {
        (&self.feed, &self.launch)
    }

    /// A rival ghost a script's camera follows: its replay's slot, its place and its pose block as the ghosts' last step
    /// left its racer entity (`ssx_ui::game::ride::RivalGhosts::playback`: the ring's read with the rider's own velocity
    /// word, `ssx_assets::ghosts::GhostPlayback::recorded_pose`; before the rewind playback wrote it one, where its idle
    /// at its start slot put it, without a block: `ssx_ui::game::ride::RivalGhosts::idle_position`); none once its
    /// playback ended or while it stands nowhere (no block and no idle).
    pub fn script_ghost(&self, id: u64) -> Option<(usize, [f32; 3], Option<ssx_assets::ghosts::GhostPose>)> {
        let (k, r, play) = self.ghosts.playback(id)?;
        if !play.playing() {
            return None;
        }
        Some(match play.recorded_pose(r) {
            Some(block) => (k, block.trajectory_position, Some(block)),
            None => (k, self.ghosts.idle_position(id)?, None),
        })
    }
}

#[derive(Resource)]
pub struct LevelGame {
    launch: Launch,
    /// The ride store's badges so far (a network session's or a map's new one is logged; a career level's are taken
    /// into the profile each frame).
    badges_seen: usize,
    feed: HudFeed,
    /// The rival ghosts (`ssx_ui::game::ride::RivalGhosts`) and the feed as set up (a restart starts over with them).
    ghosts: ssx_ui::game::ride::RivalGhosts,
    ghosts0: ssx_ui::game::ride::RivalGhosts,
    feed0: HudFeed,
    geotag_rows: Vec<Geotag>,
    fed: u64,
    /// The ride's paused frames whose HUD side ran (`ssx_bevy_world::ride::PausedFrames`).
    fed_paused: u64,
    result: Option<EventResult>,
    results_posted: bool,
    up: bool,
    ready_frames: u32,
    spawned: Instant,
    shots: Vec<(f32, PathBuf)>,
    frame_ms: Vec<f64>,
    ui_ms: Vec<f64>,
    next_log: f32,
    /// The test script's A as the keyboard's Space, let go at this clock.
    script_a_until: Option<f64>,
    /// The level script's `back`: the keyboard's C held until then.
    script_back_until: Option<f64>,
    /// The level script's `lb` / `rb`: the keyboard's bumper (Q / E) held until then.
    script_bumper_until: Option<(KeyCode, f64)>,
    /// The level script's keys and test pad buttons (`down=` / `up=`, round modinput1) for the game's input to take
    /// (`ssx-bevy-script`'s `test_input`).
    pub script_inputs: Vec<(String, bool)>,
    requests: Vec<GameRequest>,
    restart_at: Option<RestartSwitches>,
    // Discord Rich Presence (round drp1)
    /// The event's runs started over in this level (each restart one more): the presence's timer starts over.
    restarts: u32,
    ui_frames: u32,
    script: Vec<(f64, Step)>,
    clock: f64,
    shot_dir: PathBuf,
    stop_after: Option<f32>,
    stopped: bool,
    ride_seconds: f32,
    /// The results were posted: the profile's save is due.
    save_due: bool,
    /// The results request's online op ([`online`]).
    results_request: online::ResultsRequest,
    /// The results kept the run's ghost (0x825190E8; the ghost save 0x8251B9A0): the drop and its new best, until
    /// [`LevelGame::take_ghost`] takes the recording — one per ghost save task (0x825405B8, appended to the
    /// `GhostManager`'s list +0x1B8 by `FUN_824B5900` → 0x8241BAE8), in the order the results kept them.
    ghost_due: Vec<GhostDue>,
    /// The kept runs' ghosts a restart took ([`LevelGame::take_ghost_at_restart`]), for the next [`LevelGame::take_ghost`].
    ghost_kept: Vec<KeptGhost>,
    /// A restart's load of the own ghost's request ([`OwnGhostReload`]).
    own_ghost_reload: OwnGhostReload,
    /// A Global Event ride's leader ghost from the start's answer to its racer ([`live_ride::LeaderGhost`]).
    leader_ghost: live_ride::LeaderGhost,
    /// A restart in game mode 3 waits for the level start's slot +0x30 (0x8239A550 → 0x82420D18) before the run
    /// starts over ([`live_ride`]).
    live_start_due: bool,
    /// The game is paused (the simulation's +0x22, as of this frame's start).
    paused: bool,
    /// The pause holds the pads alone, and the ride steps on under it: a network session's, a Global Event's watcher's.
    runs_on: bool,
    /// Such a pause: the simulation's side of the UI held (`ssx_ui::game::sim_hold`, `step::feed_step`).
    sim_hold: Option<ssx_ui::game::sim_hold::SimHold>,
    /// `--autoplay`, and since when a tutorial popup has been up unanswered.
    autoplay: bool,
    popup_since: Option<f64>,
    /// A presses of `--autoplay` the popup up now has not answered.
    popup_presses: u32,
    popup_text: Option<String>,
    /// The permanent named flags as last seen on both sides ([`sync_named_flags`]).
    flags: std::collections::BTreeSet<u32>,
    prompts: Option<prompt_player::PromptPlayer>,
    win_after: Option<f32>,
    rival_values: Vec<u32>,
    bot_scores: Vec<u32>,
    /// A network session's level (`crate::shell::live`): the ride steps under the pause, no tutorial popups, no results
    /// (freeride: the run starts over).
    live: bool,
    /// A network session's round mode (phase 3): a run's result waits for the round's, which the session posts.
    live_rounds: bool,
}

/// A restart's own ghost: `FSGameSimulationBE` entered again (its init 0x823D1660 sets the loading flag +0x21) runs
/// `GameMode_StartDrop` from its step (0x823D2DF0 → 0x8239A550, the FE meta manager's +0x1FCD clear again since the first
/// start's ready), whose `GameMode_LoadGhostRequests` 0x8247F1B0 starts a ghost cache task (0x824B5740) that loads the
/// own ghost's type-4 request from the group's file again (`GhostCache_Update` 0x8253FB78, state 2 → 0x8244E0A0); the
/// level's start waits for it — the mode's ready test 0x8247E0F8 holds while requests are pending (+0xB40C), then
/// `Racers_SpawnEntities` —, so the restarted run's `HUD_Ready` comes after the load.
/// A restart on its way through `FSGameSimulationLoading` ([`frame`]'s switch counts): the FE update that asked for it
/// ([`ssx_ui::game::fe::FrontEnd::updates`]) and whether the switch out of `FSGameSimulationBE` has come.
#[derive(Clone, Copy, Debug)]
struct RestartSwitches {
    asked: u64,
    out_done: bool,
}

impl RestartSwitches {
    /// The switch out of `FSGameSimulationBE` comes before the frame's next FE update (the iteration `updates + 1`).
    fn out_due(&self, updates: u64) -> bool {
        !self.out_done && updates + 1 >= self.asked + frame::RESTART_SWITCH_OUT
    }

    /// The switch back into it, after the one out.
    fn in_due(&self, updates: u64) -> bool {
        self.out_done && updates + 1 >= self.asked + frame::RESTART_SWITCH_IN
    }
}

#[derive(Default)]
enum OwnGhostReload {
    /// No restart waiting for the load (or the drop has no own ghost request).
    #[default]
    None,
    /// The restart waits for the shell's load of this slot ([`LevelGame::own_ghost_reload_due`]).
    Due(usize),
    /// The restart waits for the shell's fetch of a friend's ghost whose last fetch gave none: its content id
    /// ([`LevelGame::friend_ghost_fetch_due`]).
    FriendDue(i32),
    /// The shell's load gave this (`None`: no ghost), for the level's next frame.
    Loaded(Option<ssx_assets::ghosts::GhostReplay>),
}

/// A kept run's ghost for the ghosts file: the drop, its new best and the recording (`None`: a pose sample lacked its
/// block, `GhostRecorder::recording`).
pub struct KeptGhost {
    pub drop: u32,
    pub score: u32,
    pub file: Option<ssx_formats::ghost::GhostFile>,
    /// The ghost task's bits: 4, the local save (0x825190E8: the drop's own ghost kept), and 1, the upload (0x82516D70).
    pub keep: bool,
    pub upload: bool,
    /// Bit 2, a Global Event's upload (0x824291F0, 0x824292E0): the live event manager's task takes the file
    /// (`GameUi::live_ghost_recording`).
    pub live: bool,
    /// The keep of a repost's results object (0x825190E8 with its +0x154 −1, as `Results_Process` did not run): a new
    /// slot whatever slot the drop's row names (0x824BFD68).
    pub new_slot: bool,
}

/// A ghost task waiting for the recorder: the drop, the run's value for the user header, and its bits; a Global Event's
/// task (bit 2) with the name its context gave the header (the hub's local user's, 0x82434818).
#[derive(Clone, Debug, PartialEq, Eq)]
struct GhostDue {
    drop: u32,
    score: u32,
    keep: bool,
    upload: bool,
    live: Option<String>,
    /// A repost's keep ([`KeptGhost::new_slot`]).
    new_slot: bool,
}

/// The user header's name: `FUN_82FEE5E0(header, name, 0x31)` at 0x82540FC8 is `strlcpy` — the signed-in controller's
/// gamertag (`FUN_823BD290` in 0x8251B9A0) up to its first NUL, at most 0x30 bytes.
fn header_gamertag(name: &str) -> String {
    let name = name.split('\0').next().unwrap_or_default();
    // PORT(choice): the name is cut at a character boundary at most 0x30 bytes long, so the header holds valid UTF-8;
    // an Xbox gamertag is at most 15 ASCII characters, and the console cuts the bytes.
    let mut end = name.len().min(ssx_formats::ghost::GAMERTAG_MAX - 1);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_string()
}

/// The user header's +0x32 (0x82540FDC…0x82541040): bit 0 `GAMESETUPDATA_HeadLamp` (UI 0x239) and bit 1
/// `GAMESETUPDATA_IceAxe` (UI 0x235) each when its `GearItem` +0x30 is not −1 (an item of the type committed).
fn header_gear(setup: &ssx_ui::game::fe::setup::GameSetup) -> u16 {
    const HEAD_LAMP: usize = 6;
    const ICE_AXE: usize = 2;
    u16::from(!setup.gear[HEAD_LAMP].is_cleared()) | u16::from(!setup.gear[ICE_AXE].is_cleared()) << 1
}

/// The ghost saves whose wait ends this frame, in the order they were kept: all of them once the recorder halts or its
/// +0x3C leaves 0 otherwise — the level left or restarted (`ending`) —, none before. The deflate (`GhostFile_Deflate`
/// 0x82540F50) polls +0x3C every 1 ms on a worker (0x82540F80…0x82540F9C) and takes the recording as it stands then.
fn ghost_saves_due<T>(due: &mut Vec<T>, halted: bool, ending: bool) -> Vec<T> {
    if halted || ending { std::mem::take(due) } else { Vec::new() }
}

impl LevelGame {
    // world (modworld1): the network session's and the local host's freezes ask it
    /// The shell holds the ride itself: its level not up yet, or a restart under way (`Ride::hold` is the shell's then;
    /// a freeze's end leaves it).
    #[cfg(any(feature = "net", feature = "scripts"))]
    pub fn holds_ride(&self) -> bool {
        !self.up || self.restart_at.is_some()
    }

    /// The level is drawn and its ride runs (`HUD_Ready`).
    pub fn is_up(&self) -> bool {
        self.up
    }

    /// The pad reaches the level while it rides; the front end's host takes it before and once the results show.
    pub fn takes_input(&self) -> bool {
        self.up && !self.results_posted
    }

    pub fn results_shown(&self) -> bool {
        self.results_posted
    }

    // Discord Rich Presence (round drp1)
    /// The run's result once the event ended (none while it runs, and again after a restart).
    pub fn result(&self) -> Option<&EventResult> {
        self.result.as_ref()
    }

    /// The runs started over in this level (each restart one more).
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Nothing of the test run can still come in this level under its results: no `--ride-shots` left (they follow the
    /// ride's clock, which runs on), and no `--level-script` step in a network round (whose results take them); a
    /// drop's results take none (`frame::pause_input` runs while the level takes input).
    pub fn test_run_done(&self) -> bool {
        self.shots.is_empty() && (self.script.is_empty() || !self.live)
    }

    /// A network session's round: its results are on the screen (the session posted them; the pad goes to the front
    /// end's host) or gone (the next round).
    #[cfg(feature = "net")]
    pub fn session_results_shown(&mut self, shown: bool) {
        self.results_posted = shown;
    }

    /// A network session's round on the HUD's leaderboards (`ssx_ui::game::session_board`; none outside a round).
    #[cfg(feature = "net")]
    pub fn set_session_hud(&mut self, hud: Option<ssx_ui::game::session_board::SessionHud>) {
        self.feed.session = hud;
    }

    /// The results kept the run's ghost and its recording is not taken yet ([`Self::take_ghost`]).
    pub fn ghost_pending(&self) -> bool {
        !self.ghost_due.is_empty() || !self.ghost_kept.is_empty()
    }

    pub fn take_save(&mut self) -> bool {
        std::mem::take(&mut self.save_due)
    }

    /// The kept runs' ghosts for their saves (`GhostFile_Deflate` 0x82540F50, each save task's first state): a task
    /// sleeps until the recorder's +0x3C is not 0 — stopped 3 s after the results, failed, or the game paused
    /// ([`ssx_physics::session::recorder::GhostRecorder::halted`]) — then fills the user header and deflates the
    /// recording. `leaving`: the level is left (the recorder's shutdown 0x824BBA68 removes the channels, then
    /// 0x824B6CD8 → 0x824B6BB0 → `FUN_82538200` sets +0x3C to −1 without a sample), so the recording is taken as it
    /// stands. The ghosts a restart took ([`Self::take_ghost_at_restart`]) come first, in the order kept.
    pub fn take_ghost(&mut self, ride: &Ride, gamertag: &str, leaving: bool) -> Vec<KeptGhost> {
        let mut out = std::mem::take(&mut self.ghost_kept);
        out.extend(self.take_due_ghosts(ride, gamertag, leaving));
        out
    }

    /// A restart's way through `FSGameSimulationLoading` (`doRestart` 0x825F2570 → the level message 0xB0E2239A {2} →
    /// the frame-state request 6) shuts the ghosts module down: `FMGhost` (`[0x837EB9A0]`) is in `FSGameSimulationBE`'s
    /// module list (0x823CFC60) and in no other, so the switch counts it to 0 (0x82896988 → 0x82896048) and calls its
    /// shutdown 0x824BBA68 (vtable 0x8202CB5C +0x20) → 0x824B6CD8 → 0x824B6BB0 → `FUN_82538200`: +0x3C = −1, the streams
    /// as they are (the recorder's own shutdown `FUN_82537FB8` is empty). Nothing sets it back to 0 before
    /// `FUN_82538150` — the restarted run's race start (0x824B62C0) or `MsgGameReset` 0xA04EFC6F (0x824B5B90), which only
    /// `GameLoopSceneOp_BroadcastGameReset` 0x82CFF1F0 posts, from a running scene's reset request —, and the module's
    /// load at the re-entry (`GhostRecorder_Init` 0x824BE0D8) leaves it: a save still waiting deflates the run before
    /// the restart as it stands. Taken here, before the respawn clears the recorder; [`Self::take_ghost`] hands them on.
    pub fn take_ghost_at_restart(&mut self, ride: &Ride, gamertag: &str) {
        let taken = self.take_due_ghosts(ride, gamertag, true);
        if !taken.is_empty() {
            info!(
                "level: the restart ends the kept run's ghost save's wait (the ghosts module's shutdown): its recording \
                 is kept as it stands"
            );
        }
        self.ghost_kept.extend(taken);
    }

    /// A restart waits for its own ghost's load: the drop and the request's slot ([`OwnGhostReload`]).
    pub fn own_ghost_reload_due(&self) -> Option<(u32, usize)> {
        match self.own_ghost_reload {
            OwnGhostReload::Due(slot) => Some((self.launch.drop, slot)),
            _ => None,
        }
    }

    /// A restart waits for a friend's ghost's fetch: the drop and the content id ([`OwnGhostReload::FriendDue`]).
    pub fn friend_ghost_fetch_due(&self) -> Option<(u32, i32)> {
        match self.own_ghost_reload {
            OwnGhostReload::FriendDue(id) => Some((self.launch.drop, id)),
            _ => None,
        }
    }

    /// The shell loaded the restart's own ghost ([`Self::own_ghost_reload_due`]) or fetched its friend's
    /// ([`Self::friend_ghost_fetch_due`]): `None` gave no ghost.
    pub fn own_ghost_reloaded(&mut self, replay: Option<ssx_assets::ghosts::GhostReplay>) {
        if matches!(self.own_ghost_reload, OwnGhostReload::Due(_) | OwnGhostReload::FriendDue(_)) {
            self.own_ghost_reload = OwnGhostReload::Loaded(replay);
        }
    }

    fn take_due_ghosts(&mut self, ride: &Ride, gamertag: &str, ending: bool) -> Vec<KeptGhost> {
        let rec = &ride.session.recorder;
        let due = ghost_saves_due(&mut self.ghost_due, rec.halted(), ending);
        if ending && !rec.halted() && !due.is_empty() {
            info!("level: the ghost recorder had not stopped: the kept run's recording is taken as it stands");
        }
        // the executable's own build number (`GhostFile_WriteHeader`, `Executable::build_number`)
        // PORT(choice): an update package of another XEX version than 1.02 / 3.02 names no executable the port has an
        // image of, so its ghosts carry the disc's build 0x6DA1D; the console has only the disc's build and the two
        // updates' (0x6DB6A, 0x6E1B2).
        let build = ride.world().tuning.executable.build_number().unwrap_or(ssx_formats::ghost::RECORDER_BUILD);
        due.into_iter()
            .map(|GhostDue { drop, score, keep, upload, live, new_slot }| {
                // the context's name (0x8251B9A0: `FUN_823BD290`, the controller's gamertag; 0x824291F0: 0x82434818)
                let name = live.as_deref().unwrap_or(gamertag);
                let header = ssx_formats::ghost::UserHeader {
                    gamertag: header_gamertag(name),
                    gear_flags: header_gear(&self.launch.setup),
                    score,
                    build,
                };
                let file = rec.recording(header);
                KeptGhost { drop, score, file, keep, upload, live: live.is_some(), new_slot }
            })
            .collect()
    }

    pub fn popup_presses(&self) -> u32 {
        self.popup_presses
    }

    pub fn request(&mut self, r: GameRequest) {
        self.requests.push(r);
    }

    pub fn ui_cpu(&mut self, d: Duration) {
        if self.up {
            self.ui_ms.push(d.as_secs_f64() * 1000.0);
        }
    }

    pub fn summary(&self) -> String {
        let n = self.frame_ms.len();
        let avg = self.frame_ms.iter().sum::<f64>() / n.max(1) as f64;
        let ui = self.ui_ms.iter().sum::<f64>() / self.ui_ms.len().max(1) as f64;
        let result = self.result.as_ref().map_or_else(
            || "no result".to_string(),
            |r| {
                format!(
                    "time {} ms, points {}, place {:?}, medal {:?}, failed {}",
                    r.time_ms,
                    r.points,
                    r.rank.map(|k| k + 1),
                    r.medal,
                    r.failed
                )
            },
        );
        format!(
            "{}: ride {:.1} s, {result}; frame time {avg:.2} ms average over {n} frames, the UI's CPU {ui:.2} ms",
            self.place(),
            self.ride_seconds
        )
    }

    /// The level's event on its track (`exp_… on rockies0706`).
    pub fn place(&self) -> String {
        // maps (M8b): a map's new track has no disc track
        let on = if self.launch.track.is_empty() { "a new track" } else { self.launch.track.as_str() };
        format!("{} on {on}", self.launch.event)
    }
}

/// Registers the level's game-side systems (they run while a [`LevelGame`] exists).
pub fn register(app: &mut App) {
    let up = resource_exists::<LevelGame>;
    // the spectator's camera (the world's), and a Global Event's watcher (`watch`): its camera's rider and its held
    // ride, before the frame's steps and the spawner's records
    app.init_resource::<ssx_bevy_world::camera::spectator::Spectator>();
    #[cfg(feature = "net")]
    app.init_resource::<watch::Watching>()
        .add_systems(Update, watch::frame.before(RideStepSet).before(live_ride::spawner_sync))
        .add_systems(FixedUpdate, watch::step.after(RideStepSet).after(live_ride::spawner_apply));
    // a Global Event ride's spawner around the ride's steps, the fixed clock's and the screenshot clock's (`live_ride`)
    app.add_systems(FixedUpdate, live_ride::spawner_sync.before(RideStepSet).run_if(up))
        .add_systems(FixedUpdate, live_ride::spawner_apply.after(RideStepSet).run_if(up))
        .add_systems(Update, live_ride::spawner_sync.before(RideStepSet).run_if(up))
        .add_systems(Update, live_ride::spawner_apply.after(RideStepSet).run_if(up))
        .add_systems(
            PostUpdate,
            live_ride::streamed_wants.before(ssx_bevy_world::ride::bots::RacersDrawSet).run_if(up),
        );
    app.add_systems(FixedUpdate, prompt_step.before(RideStepSet).run_if(up))
        .add_systems(FixedUpdate, feed_step.after(RideStepSet).run_if(up))
        .add_systems(Update, feed_step.after(RideStepSet).before(level_frame).run_if(up))
        .add_systems(Update, camera_type_to_fe.run_if(up))
        .add_systems(PostUpdate, sync_ui_camera.run_if(up));
    ssx_bevy_core::level_scope::scoped::<LevelGame>(app);
    ssx_bevy_core::level_scope::scoped::<ssx_bevy_core::world_bridge::ShellLevelActive>(app);
    ssx_bevy_core::level_scope::scoped::<CameraTypeLink>(app);
}

fn camera_type_to_fe(link: Option<ResMut<CameraTypeLink>>, mut ui: ResMut<GameUiRes>) {
    let Some(mut link) = link else { return };
    let picked = link.picked.take();
    let Some(t) = link.current else { return };
    let Some(fe) = ui.0.fe.as_mut() else { return };
    if fe.camera_type != Some(t) {
        info!("level: the camera's INT_CameraType is {t}");
        fe.camera_type = Some(t);
    }
    // (the switch `keep_camera`: the pick into the profile at once; nothing without it)
    if let Some(p) = picked {
        ssx_ui::game::fe::flow::store_camera_pick(fe, p);
    }
}

/// The level goes: the keys `--follow-prompts` holds are let go; the ghost controller's side of BigWorld goes with it
/// (`ssx_ui::game::liveevents::bigworld::BigWorld::reset`), and a pause it left in goes with it from the live event
/// manager (`LiveEvents::level_switched_out`, a port choice).
pub fn end(world: &mut World) {
    let paused = world.get_resource::<LevelGame>().is_some_and(|l| l.paused);
    if let Some(mut ui) = world.get_resource_mut::<GameUiRes>() {
        ui.0.bigworld_reset();
        if paused {
            ui.0.live_events.level_switched_out();
        }
    }
    world.resource_scope(|world, mut keys: Mut<ButtonInput<KeyCode>>| {
        if let Some(p) = world.get_resource_mut::<LevelGame>().as_mut().and_then(|l| l.prompts.as_mut()) {
            p.release(keys.bypass_change_detection());
        }
        if world.get_resource::<LevelGame>().is_some_and(|l| l.script_a_until.is_some()) {
            keys.bypass_change_detection().release(KeyCode::Space);
        }
        if world.get_resource::<LevelGame>().is_some_and(|l| l.script_back_until.is_some()) {
            keys.bypass_change_detection().release(KeyCode::KeyC);
        }
    });
}

/// The level's game side after its world was spawned: the HUD feed, the drop the HUD is shown for (0x8238BB00), the
/// ride held until the world is drawn, the UI over the 3-D view.
pub fn start(world: &mut World, load: LevelLoad) {
    let LevelLoad { opts, rivals, rival_idles, geotags, script, rival_values, bot_scores, tricky_warn } = load;
    let event_type =
        world.get_resource::<Ride>().and_then(|r| r.session.event.setup.event_type).map_or(-1, |t| t as i32);
    // maps (M8b): the HUD of the launch's event type (the map's mode's; the ride's event has none)
    let event_type = if opts.launch.map.is_some() { opts.launch.event_type as i32 } else { event_type };
    // the stats service's persistent part into the ride's store, the permanent named flags into the scripts' flag store
    // (chunk 10, 0x823E23E8)
    let mut badges_seen = 0;
    let mut flags = std::collections::BTreeSet::new();
    if world.contains_resource::<Ride>() {
        world.resource_scope(|world, mut ride: Mut<Ride>| {
            if let Some(fe) = world.resource_mut::<GameUiRes>().into_inner().0.fe.as_mut() {
                let names = opts.stat_names.clone();
                let link = ssx_ui::game::stats::StatsLink::begin(&mut ride.session.stats, &mut fe.profile, names);
                fe.ride_stats = Some(link);
                ride.session.seed_named_flags(fe.profile.named_flags.iter().copied());
                flags = fe.profile.named_flags.clone();
                info!("level: the flag store: {} permanent named flags from the profile", flags.len());
                badges_seen = ride.session.stats.awards[2].len();
                info!(
                    "level: the stats store: {} persistent stats, {} badges from the profile",
                    ride.session.stats.maps[ssx_physics::stats::PERSISTENT].len(),
                    ride.session.stats.awards[2].len()
                );
            }
            // the level's scripts from here on a thread: the session's inputs to them are set (the flag store's seed)
            ride.build_scripts_ahead();
        });
    }
    let launched = ssx_ui::game::ride::game_setup(&opts.launch.setup);
    // the setup the rider's load hands the ride (`shell/level.rs` `load_ride`): in a network session the commit's disc
    // simulation fields (`content.md` §17.11); the character key a package rider's stand-in's, so the items are compared
    let in_session = world.get_resource::<crate::shell::live::LiveSession>().is_some();
    let handed = match (&opts.launch.setup.presentation, in_session) {
        (Some(p), true) => ssx_ui::game::ride::game_setup(p),
        _ => launched.clone(),
    };
    if let Some(ride) = world.get_resource::<Ride>()
        && launched.character != 0
        && ride.game_setup.as_ref().is_none_or(|g| g.items != handed.items)
    {
        warn!("level: the ride was not handed the launch's game setup (`RideOptions::setup`): the event's loadout");
    }
    // a network session without the event's explore ghosts (`ghosts = off`): no medal ghosts over the course either
    // (their billboards and the race leaderboard's entrants), as the ride's racers have none
    let live_rules = world.get_resource::<crate::shell::live::LiveSession>().and_then(|l| l.rules);
    let rivals = match live_rules {
        Some(rules) if !rules.explore_ghosts => {
            info!("level: a network session without the event's explore ghosts: no medal ghosts");
            ssx_ui::game::ride::DropRivals { rider_titles: rivals.rider_titles, ..Default::default() }
        }
        _ => rivals,
    };
    let mut feed = HudFeed::new(&opts.launch.rider, tricky_warn);
    let mut ghosts = ssx_ui::game::ride::RivalGhosts::new(rivals.replays, &rivals.rivals).with_idles(rival_idles);
    feed.explore.rivals = rivals.rivals;
    // the medal ghosts' gamertag icons (0x8250CB68, attribute 0x9368E42D); the own row the live leaderboard reads at
    // every update is the game mode's list's (`ssx_ui::game::fe::explore::ExploreList`)
    let mut no_drop_screen = false;
    if let Some(fe) = world.resource_mut::<GameUiRes>().0.fe.as_mut() {
        feed.explore.pictures = fe.career.riders.iter().map(|r| (r.title.clone(), r.icon.clone())).collect();
        // PORT(choice): a launch that passed no Explore drop screen (the hub's, a network session's round, the
        // `--launch` test option) has the game mode's leaderboard list built here as the drop screen builds it
        // (0x82481A50: 0x8247C308 empties it, 0x82481540 the medal ghosts, 0x82480D70 the picked row: the own best of
        // 0x824A7B90 or a friend's ahead of it), and
        // outside a network session the rival panel (0x82480D70: UI 0x90, 0x85, 0x91, which the results' bonus
        // and the race leaderboard's own picture read) in the Explore game mode, whose drop screen writes it
        // (0x82481D10); the console launches an Explore drop only from its drop screen, whose selection built both.
        if fe.explore_list.drop != opts.launch.drop {
            fe.explore_list = ssx_ui::game::fe::explore::ExploreList::build(&fe.profile, opts.launch.drop);
            no_drop_screen = fe.game_mode == 0;
        }
    }
    if no_drop_screen && !in_session {
        let drop = opts.launch.drop;
        world
            .resource_mut::<GameUiRes>()
            .0
            .fe_call(|fe, env| ssx_ui::game::fe::globe::write_rival_panel(fe, env, drop));
    }
    feed.rider_titles = rivals.rider_titles;
    // gamemodes (M8c): a map's gamemode's board as the HUD's rows (its live leaderboards)
    let board = world.get_resource::<Ride>().and_then(|r| r.map.as_ref()?.mode.as_ref()).and_then(|m| {
        (m.gamemode.is_some() && m.rules.rivals() != ssx_content::gamemode::Rivals::None)
            .then(|| m.rules.board_values())
    });
    if let Some(values) = board {
        let rows = ssx_ui::game::ride::target_rows(&values);
        info!("level: the map's gamemode's board {values:?} as the HUD's rows");
        feed.explore.rivals = rows.clone();
        ghosts = ghosts.with_targets(rows);
    }
    let nis = world.get_resource::<Ride>().is_some_and(|r| ssx_ui::game::feed::nis_is_active(&r.state, &r.session));
    // the Freeride flag: the TU's Freeride launch, or a map's free ride (`MapLevel::apply_rules`)
    let free_ride =
        opts.launch.free_ride || world.get_resource::<Ride>().is_some_and(|r| r.session.event.setup.free_ride);
    world.resource_mut::<GameUiRes>().set_drop(opts.launch.drop, event_type, free_ride, nis);
    // the score manager's Init (0x824CE728) at the level's load: its reset's direct writes (`set_drop`'s
    // `hud::level_start`), then its `ScoreManager_FeedHud` in state 0 — the value table outlives the last level
    if world.contains_resource::<Ride>() {
        world.resource_scope(|world, mut ui: Mut<GameUiRes>| {
            let ride = world.resource::<Ride>();
            feed.score_manager_feed(&mut ui.0, &ride.state, &ride.session);
        });
    }
    // `FSGameSimulationBE`'s init: a new pause manager; the ghosts module's load empties `HUD_GhostList`
    world.resource_mut::<GameUiRes>().fe_call(|fe, _| ssx_ui::game::fe::flow::simulation_begins(fe));
    live_ride::ghost_list_emptied(&mut world.resource_mut::<GameUiRes>().0);
    // its begin (0x823D3258) posts 0x679CD6E4: the game mode's slot +0x08 (with 3.02 in a head-to-head event the
    // heat's set-up, TU2 0x82400398; nothing the port runs otherwise)
    world.resource_mut::<GameUiRes>().0.live_simulation_begin();
    let saved = world.resource::<GameUiRes>().0.fe.as_ref().map_or(-1, |f| f.profile.camera_type());
    info!("level: the profile's camera type (CTYP) {saved}");
    world.insert_resource(CameraTypeLink::default());
    if let Some(mut ride) = world.get_resource_mut::<Ride>() {
        ride.hold = true;
    }
    // the UI over the finished frame: drawn by the 3-D camera after its post-processing, or at a resolution scale by
    // the scaled scene's 2-D camera, which `display::scene_scale` gives it (`game-shell.md` §2)
    let cams: Vec<Entity> = world.query_filtered::<Entity, With<FlyCam>>().iter(world).collect();
    match cams.first() {
        Some(&c) => _ = world.entity_mut(c).insert((ssx_bevy_ui::UiCamera, IsDefaultUiCamera)),
        None => warn!("level: no 3-D camera for the HUD"),
    }
    if opts.debug_hud {
        info!("level: the viewer's debug text is on (--debug-hud)");
    }
    let live_rules = world.get_resource::<crate::shell::live::LiveSession>().and_then(|l| l.rules);
    let live = live_rules.is_some();
    let live_rounds = live_rules.is_some_and(|r| r.rounds);
    if live {
        info!("level: a network session's level (the pause, the popups and the results as multiplayer has them)");
    }
    // the world's outro fade stands aside while the shell's level is up (it has its own)
    world.insert_resource(ssx_bevy_core::world_bridge::ShellLevelActive);
    world.insert_resource(LevelGame {
        live,
        live_rounds,
        launch: opts.launch,
        badges_seen,
        feed0: feed.clone(),
        feed,
        ghosts0: ghosts.clone(),
        ghosts,
        geotag_rows: geotags,
        fed: 0,
        fed_paused: 0,
        result: None,
        results_posted: false,
        up: false,
        ready_frames: 0,
        spawned: Instant::now(),
        shots: opts.shots,
        frame_ms: Vec::new(),
        ui_ms: Vec::new(),
        next_log: 10.0,
        script_a_until: None,
        script_back_until: None,
        script_bumper_until: None,
        script_inputs: Vec::new(),
        requests: Vec::new(),
        restart_at: None,
        restarts: 0,
        ui_frames: 0,
        script,
        clock: 0.0,
        shot_dir: opts.shot_dir,
        stop_after: opts.stop_after,
        stopped: false,
        ride_seconds: 0.0,
        save_due: false,
        results_request: online::ResultsRequest::default(),
        ghost_due: Vec::new(),
        ghost_kept: Vec::new(),
        own_ghost_reload: OwnGhostReload::None,
        leader_ghost: live_ride::LeaderGhost::default(),
        live_start_due: false,
        paused: false,
        runs_on: false,
        sim_hold: None,
        autoplay: opts.autoplay,
        popup_since: None,
        popup_presses: 0,
        popup_text: None,
        flags,
        prompts: opts.follow_prompts.then(prompt_player::PromptPlayer::default),
        win_after: opts.win_after,
        rival_values,
        bot_scores,
    });
}

/// The 3-D camera's settings that decide its main texture, and the UI camera's.
type SceneCamera<'a> = (Has<Hdr>, &'a Msaa);
type UiCameraSettings<'a> = (Entity, Has<Hdr>, &'a mut Msaa);

/// Keeps a scaled scene's UI camera's HDR and MSAA equal to the 3-D camera's.
fn sync_ui_camera(
    mut commands: Commands,
    scene: Query<SceneCamera, With<FlyCam>>,
    mut ui_cams: Query<UiCameraSettings, (With<ssx_bevy_ui::UiCamera>, Without<FlyCam>)>,
) {
    let Some((hdr, msaa)) = scene.iter().next() else { return };
    for (e, ui_hdr, mut ui_msaa) in &mut ui_cams {
        if *ui_msaa != *msaa {
            *ui_msaa = *msaa;
        }
        match (hdr, ui_hdr) {
            (true, false) => _ = commands.entity(e).insert(Hdr),
            (false, true) => _ = commands.entity(e).remove::<Hdr>(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod ghost_tests {
    use super::ghost_saves_due;

    /// A kept run's save waits while the recorder records (+0x3C 0) and ends at its halt, or as the recording stands
    /// when the level is left or restarted (the ghosts module's shutdown 0x824BBA68: +0x3C −1). Before (main 6a033181) a
    /// restart left the wait on, and the save took the restarted run's recording under the first run's score.
    #[test]
    fn a_kept_ghosts_wait_ends_at_the_halt_the_exit_or_a_restart() {
        let mut due = vec![(0xA1, 500)];
        // riding on after the results: the wait goes on
        assert!(ghost_saves_due(&mut due, false, false).is_empty());
        assert_eq!(due, vec![(0xA1, 500)]);
        // two kept runs waiting (a second new best before the first's halt): both at the same halt, kept in order
        due.push((0xA1, 700));
        assert_eq!(ghost_saves_due(&mut due, true, false), vec![(0xA1, 500), (0xA1, 700)]);
        assert!(due.is_empty());
        // the level left or restarted before the halt: the recording as it stands
        let mut due = vec![(0xB2, 9)];
        assert_eq!(ghost_saves_due(&mut due, false, true), vec![(0xB2, 9)]);
        assert!(ghost_saves_due(&mut due, true, true).is_empty());
    }
}

#[cfg(test)]
mod restart_tests {
    use super::RestartSwitches;

    /// `doRestart` in FE update 10 (the simulation loop's iteration 10): 11 is the last `FSGameSimulationBE` step, 12
    /// switches out (BE's shutdown frees the pause manager), 13 is the loading state's step, 14 switches back in (BE's
    /// init makes the pause manager new). The level's frame runs before its FE updates: a switch due at iteration k
    /// comes in the frame after FE update k − 1.
    #[test]
    fn a_restart_switches_out_after_the_last_step_and_back_in_two_iterations_later() {
        let mut r = RestartSwitches { asked: 10, out_done: false };
        assert!(!r.out_due(10) && !r.in_due(10), "the last BE step (11) is still to run");
        assert!(r.out_due(11) && !r.in_due(11));
        r.out_done = true;
        assert!(!r.out_due(11), "once");
        assert!(!r.in_due(12), "the loading state's step (13) is still to run");
        assert!(r.in_due(13));
        // a stalled frame with both FE updates behind it: out, then in, in the same frame
        let r = RestartSwitches { asked: 10, out_done: false };
        assert!(r.out_due(13));
        assert!(RestartSwitches { out_done: true, ..r }.in_due(13));
    }
}
