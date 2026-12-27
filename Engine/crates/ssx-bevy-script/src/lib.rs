//! The client mods' scripts in the game (M7b): one script host on a thread of its own (8 MiB of stack: the host needs
//! about 0.6 MiB, Windows' main thread has 1 MiB), a frame behind the game — the game hands it each frame's state and
//! takes what the scripts asked for when it is there, and never waits on it. Never inside the physics step; nothing
//! reaches the simulation. In a network session the client mods' scripts run only where the server's `client_scripts`
//! allows them — the game's word on them goes to the host before anything of the session (round host2) —, and the
//! server's resources' client scripts run beside them where the player allows them (multiplayer phase 6, round net6):
//! a game without client scripts brings the host up for the first session that has some. With no client script and no
//! session the plugin adds nothing. Port feature, not in the original (`Docs/architecture/scripting.md` §15,
//! `modding.md` §11.5).

mod draw;
// API level 2 (modapi1)
mod level2;
pub use level2::ModSettings;
use level2::files::PlayedSave;
// the notice's contract with the overlay's popup (round modui1's `assets/fe/nav/overlay.json`), for its check
pub use notice::{NOTICE_EVENT, NOTICE_OK};
mod markers;
// API level 2 (modapi1): the one-time notice of what a client mod can do
mod notice;
// scripts (net7)
mod local;
// world (modworld1): the local host's world orders on the level
mod local_world;
#[cfg(feature = "net")]
mod net;
mod orders;
mod overlay;
mod snapshot;
mod sounds;
// package succession (modfiles2): the Mods screen's offers, the yes, the start's carrying out
mod succession;
// round modinput1: the test scripts' keys and test pad buttons
pub(crate) mod test_input;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use ssx_assets::content::dev::DevWatch;

use ssx_bevy_core::ride_shared::RideStepSet;
use ssx_bevy_shell::shell::game_mode::{ScriptHooks, ScriptInputs, ScriptSetup};

/// What the game starts the host with: the client mods with scripts (their folders, in the mount's order) and the
/// `--mod-dev` package (watched; restarted when its scripts change).
pub struct ScriptPlugin {
    pub big_root: PathBuf,
    pub packages: Vec<PathBuf>,
    pub dev: Option<Arc<DevWatch>>,
    /// `<app dir>/ScriptData/local`: the scripts' storage in single player.
    pub storage: PathBuf,
    /// The monitor overlay at the start (`--mod-dev`).
    pub monitor: bool,
    // maps (M8b)
    /// A mounted package provides a map: its markers are drawn here (with or without scripts).
    pub maps: bool,
    // resources (net6)
    /// A network session may bring scripts or markers (the `net` build): without anything to run at the start, the
    /// host and its parts come up with the first session that has some (`LiveContent`).
    pub sessions: bool,
    // scripts (net7)
    /// The mounted packages with server scripts (name, folder): a gamemode's run in single player's local script host,
    /// their storage in `server_storage` (`<app dir>/ScriptData/local-server`).
    pub server_packages: Vec<(String, PathBuf)>,
    pub server_storage: PathBuf,
    // the settings book (modset1)
    /// The mounted packages' settings pages (`[settings.ui]`), with a script or without: in the Mods list for the
    /// whole game.
    pub settings_pages: Vec<MountedPage>,
}

// the settings book (modset1)
/// A mounted package's settings page: its name, the page, and its name and details in the Mods list.
pub struct MountedPage {
    pub name: String,
    pub page: ssx_content::manifest::SettingsPage,
    pub shown: (String, String),
}

impl ScriptPlugin {
    /// Whether there is anything to run, draw or set (the plugin is added only then).
    pub fn wanted(&self) -> bool {
        self.now() || self.sessions || !self.settings_pages.is_empty()
    }

    // the settings book (modset1)
    /// The settings book with the mounted packages' pages, their values read from their storage folders (a page
    /// refused is logged).
    // PORT(choice): every mounted package's settings page is in the Mods list from the game's start, its
    // `settings.bin` (at most 96 KiB) read then on the main thread and written on a thread of the book's own; the
    // script host reads and tells its packages through the same book, so a package without a script gets its page and
    // keeps its values; the console had no packages.
    fn settings_book(&self) -> ssx_script::host::book::SettingsBook {
        let book = ssx_script::host::book::SettingsBook::new();
        let root = match ssx_files::create_dir_all(&self.storage) {
            Ok(()) => Some(self.storage.as_path()),
            Err(e) => {
                warn!("mods: the settings pages keep no values (no storage folder: {e})");
                None
            }
        };
        for p in &self.settings_pages {
            let owner = ssx_script::host::book::Owner::Game;
            if let Err(e) = book.add(&p.name, p.page.clone(), root, owner, p.shown.clone()) {
                warn!("mods: [{}] its settings page is not shown: {e}", p.name);
            }
        }
        book
    }

    /// Whether the host comes up at the start.
    fn now(&self) -> bool {
        !self.packages.is_empty() || self.dev.is_some() || self.maps
    }
}

/// The host's entry points as the shell takes them (`GameArgs::scripts`; pull request #185: the shell is below this
/// crate).
pub fn hooks() -> ScriptHooks {
    ScriptHooks { carry_out_successions, install }
}

/// Package succession (modfiles2): the moves the player said yes to, carried out for the played save before the
/// profile is read and before any script runs; the notes for the log.
fn carry_out_successions(save: &Path) -> Vec<String> {
    succession::carry_out(&succession::Places::new(ssx_assets::setup::app_dir(), save.to_path_buf()))
}

/// The host into the game's app: the profile played this run (the scripts' per-profile stores beside its save,
/// `storage.getProfile`), package succession's offers among the client packages mounted from `Mods/` (with the
/// mods' report), the plugin when there is anything to run, draw or set.
fn install(app: &mut App, setup: ScriptSetup) {
    let app_dir = ssx_assets::setup::app_dir();
    app.insert_resource(PlayedSave(setup.save.clone()));
    if let Some(mounted) = setup.mounted {
        let places = succession::Places::new(app_dir.clone(), setup.save);
        app.insert_resource(succession::Successions::start(places, mounted)).add_systems(Update, succession::frame);
    }
    let plugin = ScriptPlugin {
        big_root: setup.big_root,
        packages: setup.packages,
        dev: setup.dev,
        storage: app_dir.join("ScriptData").join("local"),
        monitor: setup.monitor,
        maps: setup.maps,
        sessions: setup.sessions,
        server_packages: setup.server_packages,
        server_storage: app_dir.join("ScriptData").join("local-server"),
        settings_pages: setup
            .settings_pages
            .into_iter()
            .map(|(name, page, shown)| MountedPage { name, page, shown })
            .collect(),
    };
    if plugin.wanted() {
        app.add_plugins(plugin);
    }
}

// resources (net6)
/// What brings the host up for a session (the plugin added for sessions alone, nothing to run at the start).
#[derive(Resource)]
struct ScriptStarter {
    big_root: PathBuf,
    storage: PathBuf,
    monitor: bool,
}

/// The host thread's ends and the game's side of its state.
#[derive(Resource)]
pub(crate) struct ScriptBridge {
    tx: SyncSender<worker::Job>,
    rx: Mutex<Receiver<worker::Out>>,
    /// The host's thread ended (its packages stopped, their storage written).
    done: Mutex<Receiver<()>>,
    /// A frame is with the host: the next is sent when its answer is in.
    in_flight: bool,
    /// Counts the suspensions: the answer to a frame sent before one (`sent_epoch` behind) carries no orders out.
    epoch: u64,
    sent_epoch: u64,
    /// What the scripts left up is to be taken down (a suspension, the host gone).
    clear: bool,
    /// The host thread ended (its reason), and whether that was handled (logged once, the scripts' effects taken down).
    gone: Option<String>,
    gone_handled: bool,
    /// The `--mod-dev` package's last script generation (a change restarts it).
    dev: Option<(Arc<DevWatch>, u64)>,
    // scripts (host2)
    /// The game's word on the client mods as the host has it (`None`: none sent yet).
    told: Option<worker::Word>,
    // resources (net6)
    /// The session's server scripts last sent to the host (its serial and their `LiveContent::generation`): frames go
    /// on while they run, with the client mods' scripts held or not.
    session: Option<(u64, u64)>,
    /// The session and generation whose server scripts the player's setting kept off (logged once).
    session_off: Option<(u64, u64)>,
    /// The last monitor text (the overlay) and the frames the host left for later.
    pub(crate) monitor: String,
    pub(crate) skipped: u64,
    /// The data folder's content (the level's budget for markers).
    content: Arc<ssx_assets::content::GameContent>,
    /// The game's exit: the host's stop asked for while the frames go on ([`stop_for_exit`]).
    exit: Option<ExitStop>,
}

/// How far the host's stop for the game's exit has come.
#[derive(Clone, Copy, Debug)]
enum ExitStop {
    /// The stop waits for room in the host's queue (since then).
    Sending(std::time::Instant),
    /// The host has the stop (asked at).
    Sent(std::time::Instant),
    /// The host has stopped (or the wait has ended).
    Done,
}

impl ScriptBridge {
    fn send(&mut self, job: worker::Job) -> bool {
        // the game's exit: nothing after the stop (the host's thread ends with it)
        if matches!(self.exit, Some(ExitStop::Sent(_) | ExitStop::Done)) {
            return false;
        }
        match self.tx.try_send(job) {
            Ok(()) => true,
            Err(std::sync::mpsc::TrySendError::Full(_)) => false,
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                self.gone.get_or_insert_with(|| "the script host's thread ended".into());
                false
            }
        }
    }

    // scripts (net7)
    /// A job to the host, given back when its queue is full (the caller keeps it for the next frame).
    fn send_or_return(&mut self, job: worker::Job) -> Result<(), worker::Job> {
        if matches!(self.exit, Some(ExitStop::Sent(_) | ExitStop::Done)) {
            return Err(job);
        }
        match self.tx.try_send(job) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(job)) => Err(job),
            Err(std::sync::mpsc::TrySendError::Disconnected(job)) => {
                self.gone.get_or_insert_with(|| "the script host's thread ended".into());
                Err(job)
            }
        }
    }

    // scripts (host2)
    /// How a frame shows the game to the host: with the session `live` once its word (its server's policy read) is
    /// with the host; the player's own game without a session; blind while a session's word is not in or pending.
    fn seen(&self, live: Option<&ssx_bevy_shell::shell::live::LiveSession>) -> snapshot::Seen {
        use ssx_content::policy::ClientScripts;
        match (live, self.told) {
            (None, _) => snapshot::Seen::Own,
            (Some(l), Some(Some((s, p)))) if s == l.serial.get() && p != ClientScripts::Pending => {
                snapshot::Seen::Session
            }
            _ => snapshot::Seen::Blind,
        }
    }

    /// The host has the word of no session (single player's local host is asked for only then).
    fn alone(&self) -> bool {
        self.told == Some(None)
    }

    /// The host's answer to the frame in flight (or a note), if it is in.
    fn take(&mut self) -> Option<worker::Out> {
        let r = self.rx.lock().ok()?.try_recv();
        match r {
            Ok(out) => {
                if out.frame {
                    self.in_flight = false;
                }
                Some(out)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.gone.get_or_insert_with(|| "the script host's thread ended".into());
                self.in_flight = false;
                None
            }
        }
    }
}

/// The system set the scripts' frame runs in (after the ride's step and the HUD's feed).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScriptFrameSet;

/// The host's thread started and the game's side of it made.
fn bridge(start: worker::Start, dev: Option<&Arc<DevWatch>>) -> ScriptBridge {
    let content = ssx_assets::content::GameContent::of(&start.big_root);
    let (tx, rx, done) = worker::spawn(start);
    bridge_of(tx, rx, done, content, dev)
}

/// The game's side of a host's ends.
fn bridge_of(
    tx: SyncSender<worker::Job>,
    rx: Receiver<worker::Out>,
    done: Receiver<()>,
    content: Arc<ssx_assets::content::GameContent>,
    dev: Option<&Arc<DevWatch>>,
) -> ScriptBridge {
    ScriptBridge {
        tx,
        rx: Mutex::new(rx),
        done: Mutex::new(done),
        in_flight: false,
        epoch: 0,
        sent_epoch: 0,
        clear: false,
        gone: None,
        gone_handled: false,
        dev: dev.map(|d| (d.clone(), d.status().scripts)),
        told: None,
        session: None,
        session_off: None,
        monitor: String::new(),
        skipped: 0,
        content,
        exit: None,
    }
}

/// The resources the scripts' systems read, made empty.
fn parts(world: &mut World, monitor: bool) {
    world.init_resource::<snapshot::Inbox>();
    // scripts (net7)
    world.init_resource::<local::LocalScripts>();
    world.init_resource::<markers::MarkerScene>();
    world.init_resource::<draw::DrawPool>();
    world.init_resource::<orders::OrderState>();
    world.init_resource::<sounds::ScriptSounds>();
    // API level 2 (modapi1)
    world.init_resource::<level2::Level2>();
    world.init_resource::<level2::ModSettings>();
    // the settings book (modset1): a value set is told to the host from now on
    world.resource_mut::<level2::ModSettings>().host_up();
    world.init_resource::<ssx_bevy_ui::UiOverlay>();
    world.insert_resource(overlay::Overlay { shown: monitor });
}

// resources (net6)
/// The host brought up for a session whose server has client scripts the player allows, or whose level draws
/// markers: with no client mod's script it runs only the server's (the client mods with scripts started it at the
/// start already).
fn start_for_session(
    mut commands: Commands,
    starter: Res<ScriptStarter>,
    settings: Res<level2::ModSettings>,
    live: Option<Res<ssx_bevy_shell::shell::live::LiveSession>>,
    // API level 2 (modfiles1): the profile's folder for the scripts' per-profile stores
    save: Option<Res<level2::files::PlayedSave>>,
    // scripts (net7): the server's script host speaks (its players, riders, markers, notices are the host's)
    #[cfg(feature = "net")] got: Option<Res<ssx_net::client::ScriptReceived>>,
) {
    let Some(live) = live else { return };
    let c = &live.content;
    #[cfg(feature = "net")]
    let server_scripts = got.is_some_and(|g| !g.items.is_empty());
    #[cfg(not(feature = "net"))]
    let server_scripts = false;
    if !(c.markers || (c.scripts_allowed && !c.scripts.is_empty()) || server_scripts) {
        return;
    }
    info!("scripts: the session brings client scripts or markers: the script host starts");
    let start = worker::Start {
        big_root: starter.big_root.clone(),
        packages: Vec::new(),
        dev: None,
        storage: starter.storage.clone(),
        book: settings.book().clone(),
        // scripts (net7): no map was mounted at the start: no single player gamemode to host
        server_packages: Vec::new(),
        server_storage: starter.storage.clone(),
        // API level 2 (modfiles1)
        files: level2::files::roots(save.as_deref()),
    };
    let monitor = starter.monitor;
    let b = bridge(start, None);
    commands.remove_resource::<ScriptStarter>();
    commands.queue(move |world: &mut World| {
        parts(world, monitor);
        world.insert_resource(b);
        let _ = world.run_system_cached(overlay::spawn);
    });
}

impl Plugin for ScriptPlugin {
    fn build(&self, app: &mut App) {
        // the settings book (modset1): the Mods list's settings pages, with a host or without
        let book = self.settings_book();
        app.insert_resource(level2::ModSettings::new(book.clone())).init_resource::<level2::Level2>();
        // round modinput1: a test script's keys and test pad buttons, before Bevy's input takes the frame's events
        app.init_resource::<ScriptInputs>().add_systems(PreUpdate, test_input::send.before(bevy::input::InputSystems));
        if self.now() {
            let start = worker::Start {
                big_root: self.big_root.clone(),
                packages: self.packages.clone(),
                dev: self.dev.as_ref().map(|d| d.status().root),
                storage: self.storage.clone(),
                book,
                // scripts (net7)
                server_packages: self.server_packages.iter().map(|(_, f)| f.clone()).collect(),
                server_storage: self.server_storage.clone(),
                // API level 2 (modfiles1)
                files: level2::files::roots(app.world().get_resource::<level2::files::PlayedSave>()),
            };
            let b = bridge(start, self.dev.as_ref());
            parts(app.world_mut(), self.monitor);
            // scripts (net7)
            app.world_mut().resource_mut::<local::LocalScripts>().names =
                self.server_packages.iter().map(|(n, _)| n.clone()).collect();
            app.insert_resource(b).add_systems(Startup, overlay::spawn);
            // API level 2 (modapi1): the mounted packages' notices (not the --mod-dev package: its author's own)
            app.insert_resource(notice::ModNotices::start(self.packages.clone()))
                .add_systems(Update, notice::show.after(ScriptFrameSet).run_if(resource_exists::<notice::ModNotices>));
        } else {
            // resources (net6): the host comes up with the first session that has scripts or markers
            app.insert_resource(ScriptStarter {
                big_root: self.big_root.clone(),
                storage: self.storage.clone(),
                monitor: self.monitor,
            })
            .add_systems(
                PreUpdate,
                start_for_session.after(bevy::input::InputSystems).run_if(resource_exists::<ScriptStarter>),
            );
        }
        let up = resource_exists::<ScriptBridge>;
        app.add_systems(
            FixedUpdate,
            snapshot::ride_events.after(RideStepSet).run_if(resource_exists::<ssx_bevy_world::ride::Ride>).run_if(up),
        )
        // the scripts' keys after the shell's pads took their frame (after the sign-in only the player's pad is read)
        .add_systems(
            PreUpdate,
            (snapshot::keys, policy)
                .chain()
                .after(bevy::input::InputSystems)
                .after(ssx_bevy_shell::shell::game_mode::pads_frame)
                .run_if(up),
        )
        .add_systems(
            Update,
            (
                frame,
                // API level 2 (modui1): the packages' menus to the front end, its events to the next frame
                level2::ui::run,
                // API level 2 (modrules2): the profile writes on the front end, before its read for the next frame
                level2::career::run,
                orders::fade,
                // maps (M8b)
                markers::level,
                // scripts (net7)
                markers::gates,
                markers::sync,
                markers::animate,
                // API level 2 (modview1): the model views brought to what the answer wants, before they are drawn
                level2::view::run,
                draw::overlay,
                sounds::play,
                orders::hud_timeout,
                orders::music,
                overlay::update,
                // API level 2 (modapi1): read after the overlay (the UI's build joined there), for the next frame
                level2::observe,
                // API level 2 (modreads1): the equipment flow, the HUD's values, the pad's axes, for the next frame
                level2::reads::observe,
                // API level 2 (modfiles1): the picks' dialogs, the folders shown, the background's pause
                level2::files::run,
                // API level 2 (modlook1): the looks on the worn parts, the masks, the pixel reads
                level2::look::run,
                // API level 2 (modorders1): the placements, hints and movies handed to the game's systems
                level2::place::run,
            )
                .chain()
                .in_set(ScriptFrameSet)
                .after(RideStepSet)
                .run_if(up),
        )
        .add_systems(
            FixedUpdate,
            orders::camera_target.after(RideStepSet).run_if(resource_exists::<ssx_bevy_world::ride::Ride>).run_if(up),
        )
        // round pipe2: the markers' pipelines made with the level (a script places its first marker mid-ride)
        .add_systems(ssx_bevy_core::level_scope::LevelStartup, markers::warm.run_if(up));
        // API level 2 (modui1): the menus' overlay over the scripts' draws, before the UI's build takes them
        app.add_systems(PostUpdate, level2::ui::draw.before(ssx_bevy_ui::build_frame).run_if(up));
        // the settings book (modset1): with no host the Mods list holds the settings pages alone (no script menu, so
        // no picture, colour or canvas for the overlay); the host's chain takes the menus over when one comes up
        app.add_systems(Update, level2::ui::run.in_set(ScriptFrameSet).after(RideStepSet).run_if(not(up)));
        // API level 2 (modscreen1): the movies' calls, the anchors read and the placements drawn, before the UI's build
        app.add_systems(
            PostUpdate,
            level2::screen::run.after(level2::ui::draw).before(ssx_bevy_ui::build_frame).run_if(up),
        );
        // API level 2 (modorders1): the scripts' lights at the rider's drawn pose, before the lights' upload
        app.init_resource::<ssx_bevy_world::particles::scripted::ScriptEffects>().add_systems(
            PostUpdate,
            level2::place::lights.before(ssx_bevy_render::lighting::local::DynamicLightsUpload).run_if(up),
        );
        // API level 2 (round modmenukeys1): with no host no placement takes the pointer
        app.add_systems(PostUpdate, level2::screen::no_placements.run_if(not(up)));
        // scripts (net7): single player's local script host
        let riding = resource_exists::<ssx_bevy_world::ride::Ride>;
        app.add_systems(
            FixedUpdate,
            local::apply.before(RideStepSet).before(ssx_bevy_shell::world_props::PropsSet).run_if(riding).run_if(up),
        )
        .add_systems(FixedUpdate, local::observe.after(RideStepSet).run_if(riding).run_if(up))
        .add_systems(Update, local::decide.before(ScriptFrameSet).after(RideStepSet).run_if(up))
        .add_systems(Update, local::reserve_props.run_if(up));
        app.add_systems(PreUpdate, stop_for_exit.after(bevy::input::InputSystems).run_if(up))
            .add_systems(Last, shutdown_on_exit.run_if(up));
        // scripts (net7)
        #[cfg(feature = "net")]
        app.add_systems(
            Update,
            net::inbound
                .before(ScriptFrameSet)
                .after(RideStepSet)
                .run_if(up)
                .run_if(resource_exists::<ssx_net::client::ScriptReceived>),
        );
    }
}

/// The game's word on the client mods, sent to the host when it changes and before anything of the session it names
/// (the host takes its jobs in order; a word not taken by a full queue holds everything else back a frame): no session;
/// or the session (its serial) and its server's `client_scripts` — `Pending` until the join reads it (those running go
/// on seeing nothing of it, none starts), `Allowed`, or a hold (`Refused`, `Unstated`: they stop, what they left up
/// comes down). Then the session's resources' client scripts, which run while the player allows them (resources,
/// net6), started again when the server changes them.
fn policy(mut bridge: ResMut<ScriptBridge>, live: Option<Res<ssx_bevy_shell::shell::live::LiveSession>>) {
    use ssx_content::policy::ClientScripts;
    let word: worker::Word = live.as_ref().map(|l| (l.serial.get(), l.content.client_scripts));
    if bridge.told != Some(word) {
        if !bridge.send(worker::Job::Clients(word)) {
            return;
        }
        let holds =
            |w: Option<worker::Word>| matches!(w, Some(Some((_, p))) if p != ClientScripts::Pending && !p.runs());
        if holds(Some(word)) && !holds(bridge.told) {
            // the answer of a frame sent before the hold carries nothing out
            bridge.epoch += 1;
            bridge.clear = true;
        }
        // (a word of another session or none ended the last one's resources' scripts in the host)
        if bridge.told.flatten().map(|(s, _)| s) != word.map(|(s, _)| s) {
            bridge.session = None;
        }
        bridge.told = Some(word);
    }
    // resources (net6): the server's resources' client scripts, once the session is seen
    let Some(live) = live.as_deref() else { return };
    if bridge.seen(Some(live)) != snapshot::Seen::Session {
        return;
    }
    let (c, serial) = (&live.content, live.serial.get());
    if !c.scripts_allowed && !c.scripts.is_empty() && bridge.session_off != Some((serial, c.generation)) {
        bridge.session_off = Some((serial, c.generation));
        info!(
            "scripts: the server's {} resources with client scripts do not run (Options, Multiplayer)",
            c.scripts.len()
        );
    }
    let run = c.storage.clone().filter(|_| c.scripts_allowed && !c.scripts.is_empty());
    let want = run.as_ref().map(|_| (serial, c.generation));
    if want == bridge.session {
        return;
    }
    let job = match run {
        Some(storage) => worker::Job::Session {
            packages: c.scripts.iter().map(|s| (s.name.clone(), s.folder.clone(), s.version)).collect(),
            storage,
        },
        None => worker::Job::SessionScriptsOff,
    };
    if bridge.send(job) {
        bridge.session = want;
    }
}

/// Where the host's answer goes.
#[derive(bevy::ecs::system::SystemParam)]
struct Routes<'w> {
    state: ResMut<'w, orders::OrderState>,
    draws: ResMut<'w, draw::DrawPool>,
    markers: ResMut<'w, markers::MarkerScene>,
    sounds: ResMut<'w, sounds::ScriptSounds>,
    ui: ResMut<'w, ssx_bevy_ui::GameUiRes>,
    music: Option<Res<'w, ssx_bevy_audio::music::Music>>,
    // scripts (net7)
    #[cfg(feature = "net")]
    script_send: Option<ResMut<'w, ssx_net::client::ScriptSend>>,
    // API level 2 (modapi1)
    level2: ResMut<'w, level2::Level2>,
    settings: ResMut<'w, level2::ModSettings>,
    audio: Option<Res<'w, ssx_bevy_audio::music::GameAudio>>,
    fe_audio: Option<ResMut<'w, ssx_bevy_audio::music::frontend::FrontEndAudio>>,
    // contributors' additions (round scriptprs1, from PR #142)
    capture: Option<ResMut<'w, ssx_bevy_shell::shell::game_mode::MenuCapture>>,
}

/// The game's side of what the scripts asked for (the resources the answers go to).
struct Effects<'a> {
    state: &'a mut orders::OrderState,
    draws: &'a mut draw::DrawPool,
    markers: &'a mut markers::MarkerScene,
    sounds: &'a mut sounds::ScriptSounds,
    values: &'a mut ssx_ui::game::values::UiValues,
    glyphs: Option<&'a std::collections::BTreeSet<char>>,
    // API level 2 (modapi1)
    level2: &'a mut level2::Level2,
    audio: Option<&'a ssx_bevy_audio::music::GameAudio>,
    fe_audio: Option<&'a mut ssx_bevy_audio::music::frontend::FrontEndAudio>,
    content: &'a Arc<ssx_assets::content::GameContent>,
    // contributors' additions (round scriptprs1, from PR #140)
    /// The front end's hold of its own now-playing card (`Notifications::song_card_held`), when a front end is up.
    song_card: Option<&'a mut bool>,
    // (from PR #142)
    /// The shell's hold of the menu keys (`captureMenuKeys`), when the game's shell runs.
    menu_keys: Option<&'a mut ssx_bevy_shell::shell::game_mode::MenuCapture>,
}

impl Effects<'_> {
    /// A frame's orders carried out: the draw list, the markers, the sounds, the preloads, the camera, fade, HUD
    /// message and song.
    fn apply(&mut self, report: ssx_script::host::game::FrameReport, place: orders::MusicPlace) {
        let mut o = report.orders;
        if let Some(d) = o.draws.take() {
            self.draws.set(d);
        }
        if let Some(m) = report.markers {
            self.markers.set(m);
        }
        self.sounds.push(std::mem::take(&mut o.sounds));
        // API level 2 (modapi1): the music player's orders; the menus' own sounds on the front end's UI sounds
        self.level2.player.take(std::mem::take(&mut o.music_player), self.audio, self.content);
        // API level 2 (modrules2): the rule switches set, the profile writes kept for `level2::career::run`
        self.level2.career.take(&mut o.career);
        self.level2.files.take(std::mem::take(&mut o.files), self.content);
        for (_, id) in std::mem::take(&mut o.menu_sounds) {
            if let Some(fe) = self.fe_audio.as_deref_mut() {
                fe.ui_sfx(id, 0.0);
            }
        }
        // API level 2 (modui1): the menus' orders, carried out by `level2::ui::run`
        self.level2.ui.take(&mut o.ui);
        // API level 2 (modscreen1): the screen library's orders, carried out by `level2::screen::run`
        self.level2.screen_ui.take(&mut o.screen_ui);
        // API level 2 (modview1): the model views and generated images wanted, carried out by `level2::view::run`
        self.level2.views.take(&mut o.views);
        // API level 2 (modlook1): the looks set and taken down, the reads, carried out by `level2::look::run`
        self.level2.look.take(&mut o.look, self.content);
        // API level 2 (modorders1): the placements, hints and movies wanted, carried out by `level2::place`
        self.level2.place.take(o.placed.take());
        // API level 2 (round scriptprs1): the game's song card held off while a running package says so
        self.hold_song_card(o.hide_song_card);
        // (round prmods1, from PR #149) the menus' own music silent while a running package says so
        self.hold_menu_music(o.menu_music_off);
        // (from PR #142) the menu keys held while a running package says so (a word older than the last way out is
        // not taken)
        if let Some(c) = self.menu_keys.as_deref_mut() {
            c.scripts_say(o.menu_keys);
        }
        let preload = std::mem::take(&mut o.preload);
        self.state.take(o, self.values, self.glyphs, place);
        for id in preload {
            match id.kind() {
                ssx_content::Kind::Texture => _ = self.draws.image(&id),
                ssx_content::Kind::Sound => self.sounds.preload(id),
                _ => {}
            }
        }
    }

    /// Everything the scripts left up taken down at once: an empty draw list, no markers, the sounds waiting
    /// dropped, the camera the player's own, the fade clear, their HUD message off, the song loading let go (the
    /// level's own music back: the caller's [`ssx_bevy_audio::music::Music::end_script_song`]), the game's song card,
    /// the menus' own music and the menu keys the game's again.
    fn clear(&mut self) {
        self.draws.set(Vec::new());
        self.markers.set(Vec::new());
        self.sounds.clear();
        // API level 2 (modview1): the packages' model views close, their images go
        self.level2.views.clear();
        self.state.clear(self.values);
        // API level 2 (modapi1)
        self.level2.player.clear(self.audio);
        // API level 2 (modui1): the host's menus go
        self.level2.ui.clear();
        // API level 2 (modscreen1): nothing read, placed or waiting
        self.level2.screen_ui.clear();
        // API level 2 (modrules2)
        self.level2.career.clear();
        self.level2.files.clear(self.content);
        // API level 2 (modlook1): every look taken off, the reads dropped
        self.level2.look.clear();
        // API level 2 (modorders1): nothing placed, hinted or played
        self.level2.place.clear();
        // API level 2 (round scriptprs1): the game's own song card is the game's again
        self.hold_song_card(false);
        self.hold_menu_music(false);
        if let Some(c) = self.menu_keys.as_deref_mut() {
            c.release("the scripts are taken down");
        }
    }

    /// The menus' own music held silent (`music.setGameMenuMusic(false)`) or let go, told when it changes.
    fn hold_menu_music(&self, off: bool) {
        if self.audio.is_some_and(|a| a.player.hold_menu_music(off)) {
            info!("scripts: the menus' own music {}", if off { "held silent by a package" } else { "let go" });
        }
    }

    /// The front end's own now-playing card held off (`music.hideGameCard`) or let go, told when it changes.
    fn hold_song_card(&mut self, hold: bool) {
        let Some(held) = self.song_card.as_deref_mut() else { return };
        if *held != hold {
            *held = hold;
            info!(
                "scripts: the game's own now-playing card {}",
                if hold { "held off (a package shows its own)" } else { "let go" }
            );
        }
    }
}

/// Whether an answer's orders are carried out: a note carries none, and the answer to a frame sent before a suspension
/// (its epoch behind) is left without effect — the host ran that frame before it stopped the scripts.
fn carries_orders(frame: bool, sent_epoch: u64, epoch: u64) -> bool {
    frame && sent_epoch == epoch
}

/// The scripts' frame: the host's answer carried out when it is in, the next frame's state sent when the host is
/// free.
fn frame(
    mut bridge: ResMut<ScriptBridge>,
    mut inbox: ResMut<snapshot::Inbox>,
    view: snapshot::FrameView,
    mut r: Routes,
    // scripts (net7)
    mut local: ResMut<local::LocalScripts>,
) {
    // the game's exit: the host stops (`stop_for_exit`), no frame goes to it
    if bridge.exit.is_some() {
        return;
    }
    if bridge.gone.is_some() && !bridge.gone_handled {
        let why = bridge.gone.clone().unwrap_or_default();
        error!("scripts: {why}; no script runs from now on");
        bridge.gone_handled = true;
        bridge.clear = true;
    }
    if r.sounds.content.is_none() {
        r.sounds.content = Some(bridge.content.clone());
        r.draws.content = Some(bridge.content.clone());
    }
    // scripts (net7): the local host's player
    let player = local.asked().then(|| local::player_name(&r.ui, view.rider_name().as_deref()));
    let ui = &mut r.ui.0;
    let typing = ui.text_focused();
    let glyphs = ui.fe.as_ref().and_then(|f| f.ava.glyphs.clone());
    let loc = &mut ui.loc;
    let content = bridge.content.clone();
    let mut fx = Effects {
        state: &mut r.state,
        draws: &mut r.draws,
        markers: &mut r.markers,
        sounds: &mut r.sounds,
        values: &mut ui.values,
        glyphs: glyphs.as_ref(),
        level2: &mut r.level2,
        audio: r.audio.as_deref(),
        fe_audio: r.fe_audio.as_deref_mut(),
        content: &content,
        song_card: ui.fe.as_mut().map(|f| &mut f.notifications.song_card_held),
        menu_keys: r.capture.as_deref_mut(),
    };
    if std::mem::take(&mut bridge.clear) {
        fx.clear();
        if let Some(m) = r.music.as_ref() {
            m.end_script_song();
        }
        info!("scripts: what the scripts left up is taken down (their draws, markers, fade, camera, message, sounds)");
    }
    if bridge.gone_handled {
        return;
    }
    // `--mod-dev`: a change of the package's scripts restarts it (the last good state stays when it does not build)
    if let Some((watch, seen)) = bridge.dev.clone() {
        let s = watch.status();
        if s.scripts != seen && s.broken.is_empty() && bridge.send(worker::Job::Restart(s.root.clone())) {
            bridge.dev = Some((watch, s.scripts));
        }
    }
    if let Some(mut out) = bridge.take() {
        // scripts (net7): the host's messages to the server, onto the script channel — (host2) only to the session
        // they were sent in, while it lasts
        let to_server = std::mem::take(&mut out.net);
        #[cfg(feature = "net")]
        if out.session.is_some() && out.session == view.live().map(|l| l.serial.get()) {
            net::outbound(r.script_send.as_deref_mut(), to_server);
        }
        #[cfg(not(feature = "net"))]
        drop(to_server);
        for (problem, line) in &out.lines {
            if *problem { warn!("{line}") } else { info!("{line}") }
        }
        bridge.monitor = out.monitor;
        bridge.skipped = out.report.skipped;
        // API level 2 (modapi1)
        fx.level2.api = out.api;
        // round pipe2: the hooks the packages' looks may name, requested ahead
        if let Some(hooks) = out.look_hooks {
            fx.level2.look.declare(hooks);
        }
        // scripts (net7): what the local host runs, its orders (before the next step)
        if out.frame {
            local.answer(out.local);
        }
        if let Some(looks) = out.looks {
            fx.markers.set_looks(looks);
        }
        if carries_orders(out.frame, bridge.sent_epoch, bridge.epoch) {
            let place = orders::MusicPlace {
                big_root: bridge.content.big_root().to_path_buf(),
                scope: r.music.as_ref().map(|m| m.scope().clone()),
            };
            fx.apply(out.report, place);
        }
    }
    // scripts (host2): none before the host's first word; none while a session's word holds the client mods and no
    // server script of it runs (frames go on while they do, the client mods' held or not)
    let holds =
        matches!(bridge.told, Some(Some((_, p))) if p != ssx_content::policy::ClientScripts::Pending && !p.runs());
    if bridge.told.is_none() || bridge.in_flight || (holds && bridge.session.is_none()) {
        return;
    }
    // API level 2 (modapi1): the player's settings before the frame (the host takes its jobs in order)
    while let Some(job) = r.settings.next() {
        if let Err(job) = bridge.send_or_return(job) {
            r.settings.give_back(job);
            break;
        }
    }
    let seen = bridge.seen(view.live());
    let mut f = view.build(&mut inbox, fx.state, &content, fx.values, loc, seen);
    fx.level2.fill(&mut f, fx.audio, &content);
    // a text field of the game has the keyboard: no key reaches the scripts
    f.typing = typing;
    // (round scriptprs1, from PR #142) the menu keys: whether the ride reads its input, a hold may begin, the ways out
    let capture = fx.menu_keys.as_deref();
    f.menu_keys = ssx_script::host::game::MenuKeysFrame {
        riding: inbox.riding,
        open: capture.is_some_and(|c| c.open()),
        ride: capture.is_some_and(|c| c.in_ride()),
        released: capture.map_or(0, |c| c.released()),
    };
    let server = match (view.ride(), player) {
        (Some(ride), Some(name)) => local::server_frame(f.now, ride, &mut local, &name).map(Box::new),
        _ => None,
    };
    if bridge.send(worker::Job::Frame(Box::new(f), server)) {
        bridge.in_flight = true;
        bridge.sent_epoch = bridge.epoch;
    }
}

/// How long the game waits at its exit for the host to stop its packages (their storage's last writes take at most
/// 5 s, `scripting.md` §8.3).
const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(7);

/// What the host's stop holds the game's exit for (the log's name).
const EXIT_HOLD: &str = "the scripts' storage";

// The bound of storage's last writes: `scripting.md` §8.3.
// PORT(choice): the game's exit (`shell::game_mode::exit`) asks the host to stop its packages, which write their
// storage on the host's thread, and holds the exit until it has (at most `EXIT_WAIT`, 7 s: a package's storage takes
// at most 5 s for its last writes) while the frames go on with the Saving icon; before (main 407047ec) the exit's last
// frame waited for it on the frame's thread. The console has no script host (a port feature).
/// The game's exit asked for (`ExitWait`): the stop sent to the host once its queue has room (the frames send it
/// nothing meanwhile), then its end awaited across frames; the exit is held until then, bounded ([`EXIT_WAIT`]).
fn stop_for_exit(mut bridge: ResMut<ScriptBridge>, wait: Option<ResMut<ssx_bevy_shell::shell::game_mode::ExitWait>>) {
    let Some(mut wait) = wait else { return };
    if !wait.asked() {
        return;
    }
    let b = &mut *bridge;
    let now = std::time::Instant::now();
    let state = match b.exit {
        Some(ExitStop::Done) => return,
        None => {
            wait.hold(EXIT_HOLD);
            ExitStop::Sending(now)
        }
        Some(s) => s,
    };
    let next = match state {
        _ if b.gone.is_some() => ExitStop::Done,
        ExitStop::Sending(at) => {
            b.exit = Some(state);
            if b.send(worker::Job::Shutdown) {
                ExitStop::Sent(at)
            } else {
                // the frames' answers taken, which makes room
                let _ = b.take();
                state
            }
        }
        s => s,
    };
    let next = match next {
        ExitStop::Sent(at) => match b.done.lock().map(|d| d.try_recv()) {
            Ok(Ok(())) | Ok(Err(TryRecvError::Disconnected)) => {
                info!(
                    "scripts: the script host stopped its packages ({} ms, the frames going on)",
                    at.elapsed().as_millis()
                );
                ExitStop::Done
            }
            _ => next,
        },
        s => s,
    };
    let next = match next {
        ExitStop::Sending(at) | ExitStop::Sent(at) if at.elapsed() >= EXIT_WAIT => {
            warn!("scripts: the script host did not stop within {} s: the game exits without it", EXIT_WAIT.as_secs());
            ExitStop::Done
        }
        s => s,
    };
    if matches!(next, ExitStop::Done) {
        wait.release(EXIT_HOLD);
    }
    b.exit = Some(next);
}

/// The game is closing without the shell's exit having stopped the host (the viewer's ride, a test): the host stops
/// its packages and writes their storage on its thread; the game waits for it, bounded ([`EXIT_WAIT`]).
fn shutdown_on_exit(mut bridge: ResMut<ScriptBridge>, mut exits: MessageReader<AppExit>) {
    if exits.read().next().is_none() || matches!(bridge.exit, Some(ExitStop::Done)) {
        return;
    }
    // the queue has room for it unless frames fill it: their answers are taken until it fits or the wait ends
    let start = std::time::Instant::now();
    // (a stop the exit's frames sent is not sent again)
    let sent = matches!(bridge.exit, Some(ExitStop::Sent(_)));
    while !sent && !bridge.send(worker::Job::Shutdown) && bridge.gone.is_none() && start.elapsed() < EXIT_WAIT {
        let _ = bridge.take();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let left = EXIT_WAIT.saturating_sub(start.elapsed());
    let done = bridge.done.lock().map(|d| d.recv_timeout(left));
    match done {
        Ok(Ok(())) | Ok(Err(std::sync::mpsc::RecvTimeoutError::Disconnected)) => {
            info!("scripts: the script host stopped its packages")
        }
        _ => warn!("scripts: the script host did not stop within {} s: the game exits without it", EXIT_WAIT.as_secs()),
    }
}

#[cfg(test)]
mod tests;
