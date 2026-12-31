//! The front end's game side (`Docs/research/frontend.md`): the providers the view models name, the FE manager
//! (`DAT_838AD6FC`, vtable 0x820192E0), the screen navigator ([`screens`]) and the flow manager's messages (launch
//! 0x48FA974B, go-to-screen 0x58A79604, the new-game flow). [`FrontEnd`] is driven by [`crate::game::GameUi`]:
//! [`FrontEnd::activate`], [`FrontEnd::action`] / [`FrontEnd::data_action`], [`FrontEnd::nav_action`] and
//! [`FrontEnd::update`] once per FE update.

pub mod ava;
pub mod busy;
pub mod data;
pub mod explore;
pub mod fade;
pub mod flow;
pub mod frame_state;
pub mod globe;
pub mod host;
// the `hud` provider's listener and the results message's handler (round rnbind2)
pub mod hud_provider;
// a level that did not come up (round intim1)
pub mod level_lost;
mod loadout;
mod menus;
pub mod pads;
// the profile's stopwatch, the save's time (rnsmall5)
pub mod playtime;
pub mod progression;
// the quit's loading screen's way out when the quit's return asks for no screen (rnloadabort1)
pub mod quit_back;
// the results' provider and its repost dialog (rnrepost1)
pub mod raceresults;
// screens revived by a package (modscreens1)
pub mod recommend;
pub mod revived;
pub mod ridernet;
pub mod savemgr;
pub mod screens;
// API level 2: screen anchors (modscreen1)
pub mod screen;
pub mod scripts;
pub mod wallmenu;

mod dispatch;
mod meta;
mod movies;
mod objects;

pub use globe::{clouds as globe_clouds, levels as globe_levels, look as globe_look, scene as globe_scene};
pub use loadout::{equipment, inventory, loading, setup};
pub use menus::{
    awards, boot, errorscreen, hint, menu, pause, popup, postrace, quicktrack, saveload, settings, tutorial_pause,
    unlocks,
};
pub use ridernet::{badges, credits, music, notify, onlinepass, user};

use std::path::Path;

use anyhow::Result;
use ssx_assets::career::{CareerDb, Profile, Rules};

use super::loc::Localization;
use super::values::UiValues;
use crate::avm1::Ctx;
use crate::avm1::value::Value;

/// A message the front end posts that the game's audio flow (`sfx::frontend::FlowState`) receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeMessage {
    /// 0xFCCD4EB8 {kind}: a tutorial hint or popup shown (`TutorialHint_Show` 0x824D4E60 posts {1}, the tutorial popup
    /// {0}; [`FrontEnd::popup_message`]).
    HintShown(i32),
    /// 0x7B2339FD {result}: a tutorial popup closed (the tutorial pause menu's 0x825BE868 / 0x825BE9C0 / 0x825BEB20; a
    /// hint panel's close posts nothing).
    HintClosed,
    /// 0x329E66FA {state}: the FE manager's events (0x82406AA0): 0xB (the pause menu opened) posts {2}, 0xC / 0xD
    /// (it closed: resumed / left) {3}.
    PopupState(i32),
    /// The audio event 0x8BE0E597 {opened, leaving, closed} of the FE manager's pause events (0x82406AA0 → 0x83084BC8;
    /// `audio.md` §18.7).
    PauseMenuAudio { opened: bool, leaving: bool, closed: bool },
    /// 0xDDA6AD47: the sign-in's ghosts load failed (its callback 0x825081E8 posts it before the group's save; no other
    /// code posts it).
    BootFlowLoaded,
    /// 0x17D251BE: the loadout changed (0x82495230): the equipment's new visit (0x825FDA60) and 0x8257DCF8 / 0x8257DD30
    /// before the flow hands out a rider and items.
    LoadoutRefresh,
}

/// The parameter of a movie's `Action(name, param)`: a number, or an object's numeric fields (the equipment's
/// category highlight `{category, slot}`, 0x82F938D0 reads a field by name) and its string fields (the results' rival
/// row `{showCallout, gamertag}`, 0x82F93920 reads one by name).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionParam {
    pub number: f64,
    pub fields: std::collections::BTreeMap<String, f64>,
    pub texts: std::collections::BTreeMap<String, String>,
}

impl ActionParam {
    pub fn of(cx: &mut Ctx, v: Option<&Value>) -> Self {
        let Some(v) = v else { return ActionParam::default() };
        let mut p = ActionParam { number: cx.to_number(v), ..Default::default() };
        if let Value::Object(_) = v {
            for k in cx.enumerate(v) {
                let k = k.to_string();
                if let Ok(f) = cx.get_member(v, &k) {
                    if let Value::String(text) = &f {
                        p.texts.insert(k.clone(), text.to_string());
                    }
                    let n = cx.to_number(&f);
                    p.fields.insert(k, n);
                }
            }
        }
        p
    }

    pub fn number(n: f64) -> Self {
        ActionParam { number: n, ..Default::default() }
    }

    /// A field (0x82F938D0), NaN when absent.
    pub fn field(&self, name: &str) -> f64 {
        self.fields.get(name).copied().unwrap_or(f64::NAN)
    }

    /// A string field (0x82F93920), `None` when absent or not a string.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }
}

/// What the providers read and write besides their own state.
pub struct FeEnv<'a> {
    pub values: &'a mut UiValues,
    pub loc: &'a mut Localization,
    /// Nav events to raise (`nav:event`), in order.
    pub nav_events: &'a mut Vec<String>,
    /// The nav takes an event raised now at once ([`super::nav::Nav::idle`]): none in progress, none queued.
    pub nav_idle: bool,
    /// The game's RiderNet ([`super::ridernet`]): a screen sends through its `Online` and polls once per frame.
    pub ridernet: &'a mut dyn super::ridernet::RiderNet,
    /// The live events' cache (`GameUi::live_events`' cache, which the activity manager's lookup 0x824128A8 walks on the
    /// service 0xA212043E its registry +0x14CA0 gives) and the hub's clock read for this update (0x82BEDA70, seconds;
    /// [`crate::game::signin::glue::hub_clock`]): the notification queue's gate, selection and execute, and the
    /// add-friends record's key; the pushed posts 0x406 and 0x404 write it (`user::server_activity`). A caller without
    /// a game hands an empty cache.
    pub live_events: (&'a mut crate::game::liveevents::cache::EventCache, u32),
    /// The online geotag manager (`GameUi::geocache`, the FE meta manager's +0xF98): the drop panel counts its friends'
    /// tags on the drop (0x824402A0 at 0x82386D30). A caller without a game hands an empty manager.
    pub geocache: &'a crate::game::geocache::GeoCache,
}

/// A movie the front end asked for (`FLOW_PlayMovie`, message 0x079F8094 `{name, +0x80, +0x81, +0x84}` → the movie
/// manager's handler 0x823FB4D0); the host plays it and reports its end ([`FrontEnd::movie_finished`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovieRequest {
    pub name: String,
    /// Who asked (for the log): `boot`, `attract`, `new_game`, `range`, `drop`.
    pub by: &'static str,
    /// The message's byte +0x80 (player +0x124, 0x824FA058): a stop ends the movie (0x824FA320 / 0x824FA758); set by
    /// the constructor 0x82577560, cleared by the boot logo's sender (0x8260DBD0): the boot movie cannot be skipped.
    pub can_stop: bool,
}

impl MovieRequest {
    /// The message as its constructor 0x82577560 makes it (+0x80 = 1).
    pub fn new(name: impl Into<String>, by: &'static str) -> Self {
        MovieRequest { name: name.into(), by, can_stop: true }
    }
}

/// The movie's frame from which a press skips it (`MovieManager_Skip` 0x823F94F0: the player's frame, 0x824F9F48,
/// is at least 0x3D).
pub const MOVIE_SKIP_FROM_FRAME: i32 = 0x3D;

/// What the front end hands the game when a drop is launched (the flow manager's launch 0x8259BCF8 and the
/// equipment's game setup 0x825FB078): the `ui_drop`, its place and the rider.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    /// The `ui_drop` key and name (`GLOBE_DropId` UI 0xB4; the flow manager's current drop +0x7470 / +0x7474).
    pub drop: u32,
    pub event: String,
    /// The `ge_drop`'s track (`alps0101`) and the drop's index among the track's starts.
    pub track: String,
    pub track_drop: usize,
    /// `UI_EventType` (0 TrickScore … 8 FreeRide) and `UI_DropType` (the game mode the launch sets, 0x8257B450).
    pub event_type: i64,
    pub game_mode: i64,
    /// The TU's Freeride (`A_GameFreeride`, the drop screen's button): the drop's event with TU2's flag +0x10774 set
    /// (`ssx_physics::event::EventSetup::free_ride`); `event_type` stays the drop's.
    pub free_ride: bool,
    /// The rider's `character` name: `GAMESETUPDATA_CharacterKey`'s (`setup`), or — when the inventory has no rider
    /// equipped (the `--launch` test option alone) — [`equipment::Equipment::rider_name`].
    pub rider: String,
    /// The game setup the launch commits (`FE_CommitLoadoutToGameSetup` 0x82498BA0, [`setup`]): the rider and one
    /// `GearItem` per `GearItemType` (read by 0x82D00268 and 0x8293F298).
    pub setup: setup::GameSetup,
    /// Launched by the new-game flow (message 0x48FA974B from state 0xB) or the globe's tutorial branch,
    /// without the equipment screen.
    pub direct: bool,
    // maps (M8b)
    /// A map's ride from the Maps page (`ava::maps`; `drop` 0: no `ui_drop`).
    pub map: Option<MapLaunch>,
    // screens revived by a package (modscreens1)
    /// A quick-select drop's launch from the QuickTrack screen ([`quicktrack`]): the drop is the session's (no vault
    /// holds it), so the level builds its event from the template and this pair.
    pub quick_select: Option<ssx_assets::career::quick_select::QuickSelectDrop>,
    // the live events' generated drops as a ride reads them (rntwinride1)
    /// A live event's generated drop's launch (the Global Events' drops, game mode 3): the drop is the run-time
    /// collection the maker 0x82EACD70 made (no vault holds it), so the level builds its event from the record the
    /// maker left ([`crate::game::liveevents::drops::GeneratedDrops::launch`]).
    pub generated: Option<ssx_assets::career::generated::GeneratedDrop>,
}

// maps (M8b)
/// A map launched from the Maps page or `--launch-map` (`Docs/architecture/content.md` §24): its id, its title (shown
/// as the launch's event), its layout's track (empty: a new track).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapLaunch {
    pub id: String,
    pub title: String,
    pub track: String,
    // gamemodes (M8c)
    /// The mode it is ridden in: a built-in mode's name or a gamemode's id (`content.md` §26).
    pub mode: String,
}

/// The front end.
pub struct FrontEnd {
    pub career: CareerDb,
    pub rules: Rules,
    pub profile: Profile,
    /// The FE manager's current screen (vtable +0x2C set, +0x30 get; ids: [`screens`]).
    pub screen: u32,
    /// The FE manager's +0x24 (vtable +0x20: the main menu's mode, 1 World Tour, 2 free ride, …).
    pub fe_mode: i32,
    /// The flow manager's game mode (`FlowManager_SetGameMode` 0x8257B450: −1 none, else a `UI_DropType`).
    pub game_mode: i64,
    /// The flow manager's +0x7258 (the main menu's selection: 1 World Tour, 3 free ride / activity, 4 quick
    /// select, 0 Explore).
    pub menu_selection: i32,
    pub boot: boot::BootFlow,
    pub menu: menu::MainMenu,
    pub globe: globe::Globe,
    /// The 3-D globe's scene (`None` when its vault data does not load).
    pub globe_scene: Option<globe::scene::GlobeScene>,
    /// The front end's 3-D scene is made (0x823F5D38 at the sign-in job's end 0x82396B58: the globe entity
    /// 0x824F7A10 and the render objects behind the menus); before it nothing of the scene is drawn.
    pub scene_made: bool,
    /// The FE meta manager's byte +0x1FD8: the next `FMMetaManager_Update` posts 0xE8A4902F to the globe entity and
    /// clears it ([`flow::rebuild_post`]). 0 from the constructor (0x82385ABC); 1 at the sign-in job's callback after
    /// the scene is made (0x82396C8C, [`flow::profile_job_done`]). The image's other setter is a range purchase's:
    /// `FERangePurchaseMessage` (0x8D624BE8) → 0x823853B0 → the StoreManager's operation 0x1A (0x8249BEF8, then
    /// 0x8249BF50 from 0x82384D64), whose reply 0xDEA14004 with status 0 runs the callback 0x82383F20, which sets the
    /// byte (0x82383F4C; another status leaves it). The port has no range purchase yet: the store round that adds
    /// one sets this there.
    // Docs/research/ridernet/r06b-x26-drop-db-rebuild-triggers.md §1.2 (W3), §4
    pub drop_db_post_due: bool,
    /// The drop database (the vault object 0x27364537, FMGameRender's +0x60; [`crate::game::drop_db`]).
    pub drop_db: crate::game::drop_db::DropDb,
    pub equipment: equipment::Equipment,
    pub loading: loading::Loading,
    pub user: user::UserData,
    pub dimmer: user::Dimmer,
    /// The `onlinepass` provider ([`onlinepass`]).
    pub online_pass: onlinepass::OnlinePass,
    pub new_game: flow::NewGameHost,
    /// The movie playing or asked for (the host plays it).
    pub movie: Option<MovieRequest>,
    /// The movie manager's queue behind it (0x823F95C8 queues the requests, its update plays them in order).
    pub movie_queue: std::collections::VecDeque<MovieRequest>,
    /// The movie manager's +0x58: render steps until the stop a skip asked for (−1: none; `FLOW_PlayMovie` sets −1).
    pub movie_skip: i32,
    /// The render loop's clock, whose steps run the movie manager's update ([`FrontEnd::render_frame`]).
    pub render: movies::RenderLoop,
    /// The player took a stop ([`MovieRequest::can_stop`]): the host ends the movie.
    pub movie_stop: bool,
    /// The current movie has been in the manager through an FE update; its end was reported before that
    /// ([`FrontEnd::movie_finished`]).
    movie_seen: bool,
    movie_end: bool,
    /// Counts the manager's current movies (a host tells a movie whose end it has reported from the next one).
    pub movie_serial: u32,
    /// The FE meta manager's +0x1FE4: a movie's end (`MovieFinishedMessage` 0x0D55DF51 → the adapter 0x82395F98) sets
    /// it, the meta update takes it ([`FrontEnd::update`]); ends before that update count once.
    pub movie_finished_latch: bool,
    /// The flow manager's progression queue (+0x7260…+0x746C, [`progression`]).
    pub progression: progression::Progression,
    /// The campaign as its constructor starts it (`Campaign_InitRanges` 0x82580A40; empty without the globe's data):
    /// a profile is read into it ([`ssx_assets::career::globe::focus::CampaignGlobe::merge_start`]).
    pub campaign_start: ssx_assets::career::globe::focus::CampaignGlobe,
    /// The drop launched and not yet played (the host rides it, then calls [`FrontEnd::ride_finished`]).
    pub launch: Option<Launch>,
    /// The TU's Freeride asked on the drop screen (`A_GameFreeride`): the drop whose next launch is a free ride. The
    /// game's flow flag +0x10774 (set at 0x825ba260, cleared by the plain advance at 0x825ba1f4 and the globe
    /// provider's constructor at 0x825b89e8); the launch takes it once, the equipment's back clears it.
    pub free_ride_drop: Option<u32>,
    // world (modworld1)
    /// The rider a server script set (`setRiderCharacter`, a network session's, or single player's local host's on a
    /// map): its career key, which the port's launches equip in the profile's last rider's place
    /// (`loadout::equipment::launch_loadout`); none outside the session or the map's level.
    pub session_rider: Option<u32>,
    /// In a drop (between the launch's loading screen and the results' continue).
    pub in_drop: bool,
    /// The last result's success: the flow manager's +0x747C (0x825796E0 from `Results_CampaignSuccess` 0x8251CAB0).
    pub last_success: Option<bool>,
    /// The flow manager's current drop (+0x7470, set by the launch 0x8259BCF8 and a drop chosen on the globe,
    /// 0x8238E930).
    pub current_drop: u32,
    /// The flow manager's +0x7478: the last result's drop (written with +0x747C by 0x825796E0).
    pub last_result_drop: u32,
    /// The tutorial hint manager and the popup handler.
    pub hints: hint::Hints,
    pub popups: popup::Popups,
    /// The save library's dialogs and the lead profile's load flow ([`saveload`]).
    pub saveload: saveload::SaveLoad,
    /// The game's saves: the save jobs, the library's flows, the device ([`savemgr`]).
    pub savemgr: savemgr::SaveManager,
    /// The executable that runs (the title update the game mounted, else the disc's; the shell sets it before the
    /// profile's load): 3.02's stats registration and save job (`ssx_physics::executable::Executable`).
    pub executable: ssx_physics::executable::Executable,
    /// A frame state was requested (0x828954A8: `[0x838F1E24]` = 1, `[0x83817B78]` the state): the frame-state machine
    /// (0x82895AA8) switches at the next frame, before the state's step — the sign-in's save end asks for state 2
    /// ([`flow::front_end_frame_state_begins`]).
    pub frame_state_due: bool,
    /// The frame state the simulation loop runs ([`frame_state`]).
    pub frame_state: frame_state::FrameState,
    /// A requested switch, at the next FE update ([`FrontEnd::request_frame_state`]).
    frame_state_request: Option<frame_state::FrameState>,
    /// The next FE update is a frame-state switch's: no state's step runs ([`FrontEnd::switch_update`]).
    switching: bool,
    /// The front end's frame state's pad records and its gate of the UI manager's reader ([`frame_state`]).
    pub front_end_pads: frame_state::FrontEndPads,
    /// The startup state's pad records (0x823D5E28).
    pub startup_pads: frame_state::PadRecords,
    /// The level's state's pad records (`FSGameSimulationBE`'s +0x2C, their last poll +0x7AC; [`frame_state::step`]).
    pub level_pads: frame_state::PadRecords,
    /// `FSGameSimulationBE`'s +0x21: the level's frame state runs its loading branch (0x823D2E54…0x823D2F7C: the
    /// level's start 0x8239A550, no tutorial manager, no ride's frame). Set by its init (0x823D1660 at 0x823D180C), at
    /// every switch into the state; cleared by `HUD_Ready`'s message 0xF19EE57A (its listener 0x823D1070 at BE+4:
    /// `stb` 0 to +0x1D, [`frame_state::hud_ready`]).
    pub be_loading: bool,
    /// The UI manager's +0xBCC: its reader runs (1 from its constructor 0x825763C8; the front end's frame state turns
    /// it off and on, 0x8237E468 / 0x8237E478).
    pub reader_on: bool,
    /// The input lock as the reader takes it: [`FrontEnd::input_lock`] after the save library's step (in
    /// `FMMetaManager_Update`, before the UI manager's update), so a provider's lock (the music's, 0x825D9DC0 in the
    /// providers' update 0x825965F0) counts from the next update.
    pub reader_lock: i32,
    /// The playing movie's frame as the host's player shows it (a skip before [`MOVIE_SKIP_FROM_FRAME`] is refused).
    pub movie_frame: i32,
    /// The pause menu.
    pub pause: pause::Pause,
    /// The game's pause manager (`[0x838AB8F0]`): stepped by the host, [`FrontEnd::pause_step`].
    pub game_pause: pause::PauseManager,
    /// A level's frame state is up: its pause manager exists (init 0x823D1660, shutdown 0x823D1198) and takes the
    /// reasons ([`pads`]); set by [`flow::simulation_begins`], cleared by the way out.
    pub simulation: bool,
    /// The player's pad, the pads' connection, the system UI ([`pads`]).
    pub pads: pads::Pads,
    /// The FE meta manager's latches of a level's load (+0xF55 / +0xF57 / +0xF58, [`flow::latches`]).
    pub load_latches: flow::LoadLatches,
    /// The profile's stopwatch (the game object's +0x7218) and the race latch its update reads ([`playtime`]).
    pub playtime: playtime::Playtime,
    /// What the flows ask of the online geotag manager (FMMetaManager +0xF98), handed over after the update
    /// ([`crate::game::geocache::glue::calls`]).
    pub geocache_calls: Vec<crate::game::geocache::Call>,
    /// The online geotag manager's configuration as the store reads it (the registry's manager 0x1795D3AC with +0xBF09
    /// set: `Store_Refresh` 0x82524244…0x82524284, the price 0x82523BF4…0x82523C3C), `None` while it keeps none: handed
    /// over after the manager's update ([`crate::game::geocache::glue::frame`]), taken by the inventory each time it is
    /// taken out ([`equipment::inv`]).
    pub geotag_prices: Option<ssx_assets::career::store::GeotagPrices>,
    /// The FE manager's +0x2E (0x824070D0 / 0x824070C8): change the equipment at the ready loop (0x825D7B98,
    /// [`crate::game::hud::nis`]); the quit's return (0x82635980) then goes to screen 0x30 and clears it.
    pub change_gear: bool,
    /// The FE manager's +0x2C (slot +0x6C 0x824070E0 sets, +0x68 0x824070D8 reads; 0 from the constructor, 0x82401F20):
    /// set by `setQuitToMainMenu` ([`flow::set_quit_to_main_menu`]); outside the World Tour the quit's return
    /// (0x82635980) then goes to the main menu and clears it, and `A_GameQuitComplete` shows no disconnect popup.
    pub quit_to_main_menu: bool,
    /// The FE meta manager's +0xEEB: a level came up (`HUD_Ready`'s message 0xF19EE57A, 0x8237E7F8) since the front
    /// end's frame state last began ([`flow::front_end_frame_state_begins`] takes it: 0x82381C88).
    pub hud_ready_seen: bool,
    /// The camera's `INT_CameraType` (0x53; `[0x837D9C88]+0x50` → 0xF72365AC) as the host last reported it.
    pub camera_type: Option<i32>,
    /// The race start's write of the camera's `INT_CameraFallbackType` ([`flow::race_start_camera`]); the host takes
    /// it to the camera.
    pub camera_restore: Option<i32>,
    /// The FE meta manager's +0xF50 / +0xF51 / +0xF52 (a level's setup, its start still due, its streaming ready) and
    /// the countdown of its object +0x1FD4 (+0x14; −1 idle) to `A_GameGameplayStarted` ([`flow::stream_ready`]).
    pub level_start: flow::LevelStart,
    /// The game's screen fader (0x838BF8C4, [`fade`]): stepped by every FE update, drawn after the UI.
    pub fader: fade::Fader,
    /// A level's ride runs (the host sets it every frame): the host steps the fader with the ride's simulation steps
    /// and the FE update does not ([`fade`]: the game's meta update and its simulation step run in the same frame).
    pub fader_by_ride: bool,
    /// A network session's level runs (port feature, `Docs/architecture/multiplayer.md` §6.4, §10.9; the host sets it):
    /// the pause menu's restart is disabled, tutorial popups are withheld.
    pub network_session: bool,
    /// The tutorial popups a network session withheld (their keys), for the host's log; the host takes them.
    pub withheld_popups: Vec<String>,
    /// The option "Range movies" (port feature; the launcher's `--range-movies`, the Options' Movie Settings): at every
    /// selection of a range on the World Tour's range screen (the game's, the default) or at its first selection in the
    /// profile only ([`globe`]'s `Globe_SelectDrop`, the profile's [`ssx_assets::career::profile::range_movies`]).
    pub range_movies: ssx_config::port_options::RangeMovies,
    /// The option "Menus" (port feature; the launcher's `--menu-focus`, the Options' Menu Settings): the game's main
    /// menu, pause menu and settings menu open on their first item (the game's, the default) or on the item last picked
    /// ([`menu`], [`pause`], [`settings`]).
    pub menu_focus: ssx_config::port_options::MenuFocus,
    /// (round qol1) The quality-of-life switches as applied (port feature; `settings.json`, the Options' Camera and Menu
    /// Settings): all off — the original game — unless the player turned one on; the host sets them at the start from
    /// the file and hands the camera's to the ride's camera.
    pub qol: ssx_config::port_options::Qol,
    /// (round padicons1) The button pictures the screens and the HUD draw (port feature; `settings.json`, the Options'
    /// Menu Settings): the Xbox 360's — this disc's — unless the player picked the PlayStation 3's; the host sets it at
    /// the start from the file, the UI's movies take it at its next update (`crate::game::icons`).
    pub button_icons: ssx_config::port_options::ButtonIcons,
    /// (round modfe2) The entries of the port's code-built menus the packages hide (menu → entries,
    /// `ssx_content::ui::flow::menus`); [`FrontEnd::shown`].
    pub hidden: std::collections::BTreeMap<&'static str, std::collections::BTreeSet<&'static str>>,
    /// Package strings the front end shows until string tables come (M6, `content.md` §17.6): added to the
    /// localisation at the next call ([`crate::game::GameUi::fe_call`]).
    pub pending_strings: Vec<(String, String)>,
    /// `DAT_838c6a40`: set by the score manager's survive-to-death loop (0x824CBDB0), taken by the next level start's
    /// fade-in (0x824691E8: 1.5 s after 0.5 s instead of 1 s).
    pub loop_fade_in: bool,
    /// The busy icon's state (0x838CCFA0…, [`busy`]).
    pub busy: busy::BusyIcon,
    /// The post-race menu.
    pub post_race: postrace::PostRaceMenu,
    /// The Explore game mode's leaderboard list (+0x8F18), which the live leaderboard reads.
    pub explore_list: explore::ExploreList,
    // screens revived by a package (modscreens1)
    /// The QuickTrack provider and the game interface's fields it uses ([`quicktrack`]).
    pub quick_track: quicktrack::QuickTrack,
    /// The `ui_drop` class's capacity and the vault collections' own table fields, for the live events' generated
    /// drops ([`crate::game::liveevents::drops`]).
    pub ui_drops: crate::game::liveevents::drops::UiDropClass,
    /// The awards provider ([`awards`]).
    pub awards: awards::Awards,
    /// Every `ge_snowboard` with its name, in the class's order (`GlobeData::snowboards`; none without the globe's
    /// data): the QuickTrack board list's tail.
    pub snowboards: Vec<(u32, String)>,
    /// The screens packages opened, one per flow, the latest kept ([`revived`]).
    pub revived: Vec<revived::Opened>,
    /// The recommendation service (`IGlobeRecommend`, the FE meta manager's +0xF4C).
    pub recommend: recommend::Recommend,
    /// A level that did not come up: its way back and its message ([`level_lost`]).
    pub level_lost: level_lost::LevelLost,
    /// The quit's loading screen's way out when the quit's return asked for no screen, and its prompt ([`quit_back`]).
    pub quit_back: quit_back::QuitBack,
    /// The settings provider of the current view model.
    pub settings: settings::Settings,
    /// The flow manager's pending unlock notices (+0x44; `RESULT_UnlockItemList` 0x1EF).
    pub unlocks: Vec<unlocks::UnlockItem>,
    /// The end-of-campaign hint's waits (`raceresults` +0xC3, `unlocks` +0x9C; 0x825CBFE8 / 0x825BB0C0, updates
    /// 0x825CBC38 / 0x825BB050) until `TUTORIALHINT_IsDone` (0x216).
    pub results_hint_wait: bool,
    pub unlocks_hint_wait: bool,
    /// What the UI asked of the game around it (pause, resume, restart, leave); the host takes them.
    pub requests: Vec<pause::GameRequest>,
    /// The FE manager's play-sound requests (UI sound ids, [`FrontEnd::play_sound`]); the host takes them
    /// (`GameUi::take_ui_sounds`) and plays them.
    pub ui_sounds: Vec<i32>,
    /// The messages the front end posted that the game's audio flow receives (`GameUi::take_fe_messages`).
    pub messages: Vec<FeMessage>,
    /// The audio settings of the "Fe" store as UI values: the vault's defaults (`audio_fe_settings`, 0x830C0650; reset
    /// 0x83086A00) and the current values, written at the boot (0x82548B20).
    pub audio_defaults: [(u16, i32); 9],
    pub audio_store: [(u16, i32); 9],
    /// Data objects to publish now (the providers' explicit publishes).
    pub publish: Vec<String>,
    /// Actions the game posts (message 0xAC100001: the data store's handler 0x82F9E2B8 → 0x82F9D480 dispatches them
    /// by name like a movie's `Dispatcher.Action`); `GameUi` routes them through the active providers.
    pub game_actions: Vec<(String, ActionParam)>,
    /// The activity manager's notification queue and the `notification` provider's state ([`notify`]).
    pub notifications: notify::Notifications,
    /// The `tutorialpausemenu` provider: the tutorial popups ([`tutorial_pause`]).
    pub tutorial_pause: tutorial_pause::TutorialPause,
    /// The FE manager's +0x34 (0x82E10570): a `tutorial` provider exists (FE events 0x10 / 0x11 from 0x825C0320 /
    /// 0x825BF368, handler 0x82406AA0); the tutorial manager's input choice waits for it.
    pub tutorial_ui: bool,
    /// The `badges` provider (RiderNet's home and its badges screen, [`badges`]).
    pub badges: badges::Badges,
    /// RiderNet's friends ([`crate::game::friends`]) and the `activityfeedfriend` provider ([`ridernet::friends`]).
    pub friends: crate::game::friends::Friends,
    pub friend_screen: ridernet::friends::FriendScreen,
    /// The `wallmenu` provider ([`wallmenu`]).
    pub wall_menu: wallmenu::WallMenu,
    /// The activity manager's counters of what the game paid itself (+0x14CD8 / +0x14CDC / +0x14CE0; its Save
    /// 0x82452328 and Load 0x82452C90 keep them in the activity chunk after the ids, `ActivityChunk::while_out`, which
    /// the shell loads into and writes from here).
    pub counters: crate::game::activity::Counters,
    /// The feed manager's functor on ActivityFeed's pushed posts: installed at the end of the online sign-in op
    /// (0x82460850 at state 10 of 0x824B1098), dropped at a sign-out.
    pub server_activity: Option<crate::game::activity::push::ServerActivity>,
    /// The online sign-in op and its check ([`crate::game::signin`]), run by the frame's glue.
    pub signin: crate::game::signin::glue::SignIn,
    /// The feed manager's wall (its feed and the listed results, UI 0xF), which step 9's sync fills.
    pub feed: crate::game::activity::wall::Wall,
    /// The online data cache's boards (0x8289E4D8's entries), which step 7's read fills.
    pub boards: crate::game::records::board::Boards,
    /// The last results object's online part, from `Results_Process` to its outcome ([`crate::game::records::results`]).
    pub results_run: Option<crate::game::records::results::ResultsRun>,
    /// The `raceresults` provider's own state ([`raceresults::RaceResults`]).
    pub raceresults: raceresults::RaceResults,
    /// `FERepostResultsMessage` {0} handled (0x82383AB8 → 0x8247D860 with the byte 1) since the level took the last:
    /// each sends the Explore mode's held request again, a new results object with +0x1BC set.
    pub explore_reposts: u32,
    /// The Locker component's list +0x678 as far as the results leave requests in it: the upload jobs'
    /// `setOwnerGroup` still unanswered when their results object ended ([`crate::game::records::results::ResultsRun::locker`]).
    pub locker: Vec<crate::game::records::upload::OwnerGroup>,
    /// 0x8251AA48's wall posts (`records::posts::RecordPost`) until their answers, which change nothing (the
    /// completion 0x82453090 names no post to delete).
    pub record_posts: Vec<crate::game::records::posts::RecordPost>,
    /// The level message 0xB0E2239A's payloads sent since the frame's glue last ran (a restart's 2, 0x824047E0; a
    /// quit's 5, 0x82404860): the live-event manager's handler 0x824285C0 takes them
    /// ([`crate::game::signin::glue::game_frame`]).
    pub level_messages: Vec<i32>,
    /// The player's race interface (`IRaceInterface`, the player entity's 0xF72365AC component, 0x82439538) as the
    /// level frame last handed it over: the restart's and the leaving's branch-0 request reads it
    /// ([`crate::game::records::restart::mode_slot`]); `None` outside a level.
    pub race_interface: Option<crate::game::liveevents::ride_end::RideEnd>,
    /// Branch 0 of the race-end request: the mode objects' latches +0xB41B, the queued coordinators and the sends
    /// ([`crate::game::records::restart`]).
    pub restart_reports: crate::game::records::restart::RestartReports,
    /// The hub's status as its last change message 0x53D8507F posted it (0x828A7BB0: the Blaze hub's internal states
    /// 6-11 as 1-6, else 0; the port's word is `SignIn::status`), which the FE manager's handler 0x82393E30 reads.
    pub hub_status: i32,
    /// The FE manager's byte +0x2004: 0x82393E30 sets it when the hub's status becomes 6, only the manager's
    /// constructor clears it (0x82385B64); the upload's end 0x8247C180 reads it.
    pub hub_logged_in_once: bool,
    /// The live events' saves asked for (`liveevents::Message::Save`, 0x82422558) and not yet requested.
    pub live_event_saves: u32,
    /// The live event manager's messages whose receivers are the ride's (`liveevents::Message::reaches_ride`: the
    /// player's game-state values, the leader's ghost, the run's ghost upload), in their order, until the level takes
    /// them (`GameUi::take_live_ride`).
    pub live_ride: Vec<crate::game::liveevents::Message>,
    /// What the front end asked of the live event manager in this FE update ([`crate::game::liveevents::front::Call`]),
    /// handed over right after it.
    pub live_calls: Vec<crate::game::liveevents::front::Call>,
    /// The live event manager's posts of this frame whose listeners are the front end's, in their order
    /// ([`crate::game::liveevents::front::Post`]), taken in the same pass (`GameUi::live_posts`).
    pub live_posts: Vec<crate::game::liveevents::front::Post>,
    /// The globe's selection (`GlobeSelectionData`: FE+0xFB4 the node's type, FE+0xFB8 its key), which the node handler
    /// 0x8238B320 stores (`0x8238B3B4`, `0x8238B3D8`) and the level's setup message 0x29FBCF22 sets to a drop
    /// (0x82384C60); the live event manager reads it (0x82429400, 0x82428790).
    pub globe_selection: crate::game::liveevents::screen::Selection,
    /// The live event manager's +0x3F0 as its slot +0x3C answers the commit 0x82393940 (the game copies it after each
    /// FE update and each frame of the manager, [`crate::game::liveevents::front::calls`]).
    pub live_request: i32,
    /// FE+0x1FCD: the level start's first frame has run (slot +0x2C called, 0x8239A60C; cleared when slot +0x30
    /// answers, 0x8239A6CC).
    pub drop_start_done: bool,
    /// The activity feed provider's welcome hub ([`crate::game::activity::welcome::Provider`]).
    pub welcome: crate::game::activity::welcome::Provider,
    /// The FE manager's +0x48: the welcome hub's exit save runs (set by 0x82403B18, cleared by its end 0x82401CE0).
    pub exit_save: bool,
    /// The badge manager's progress per definition (+0x1BC, by FNV-1 of the name) from set A's stats blocks
    /// ([`scripts`], `StatsStore::badge_progress`); not saved.
    pub badge_progress: std::collections::BTreeMap<u32, f32>,
    /// The badge manager's +0x455CC: one more at each `DO_AwardBadge` taken while the stats store is writeable
    /// (0x824E19A8 → 0x824889C0 counts before it looks the badge up, so an award of a badge held or not defined counts
    /// too; [`scripts`], [`crate::game::stats::level_exchange`]); 0 from the constructor (0x82488F10), the badges
    /// provider's activation (0x82488F38) and the badges' summary (0x824571C8, [`notify::tasks`]); not saved.
    pub badge_awards: i32,
    /// The achievement manager (FMMetaManager +0xF60, [`crate::game::achievements`]): the nodes' calls from set A
    /// ([`scripts`]) and the ride's store ([`crate::game::stats::level_exchange`]), written by [`Self::update`].
    pub achievements: crate::game::achievements::AchievementManager,
    // the port's achievements (round rnachieve1): the notices, the account's mirror, the record's write
    /// The port's notices of the ids unlocked for the first time (on while the Options' "Achievement Notices" is,
    /// [`crate::game::achievements::notice`]); the host draws the one shown.
    pub achievement_notices: crate::game::achievements::notice::Notices,
    /// The live events the friends are in and the player's own told to them (round rnfriendjoin1).
    pub friend_events: crate::game::friend_events::FriendsIn,
    /// Who else is at the player's live event now (round rnridejoins1).
    pub event_riders: crate::game::event_riders::glue::InEvent,
    /// Joining an event from RiderNet's pages ([`ridernet::event_join`]).
    pub event_join: ridernet::event_join::Joining,
    /// The way into a live event from outside, and sharing one (round rnjoin1).
    pub event_entry: ridernet::event_entry::front::EventEntry,
    pub event_share: ridernet::event_share::Sharing,
    /// The RiderNet account's mirror of [`crate::game::achievements::AchievementManager::unlocked`].
    pub achievement_mirror: crate::game::achievements::mirror::Mirror,
    /// The record changed since the host last wrote it beside the profile ([`Self::take_achievements_changed`]).
    achievements_changed: bool,
    /// The running level's link of the profile's stats and the ride's store ([`crate::game::stats::StatsLink`]);
    /// `None` outside a level.
    pub ride_stats: Option<crate::game::stats::StatsLink>,
    /// The game's objective set A between the levels ([`scripts`]: `stats\awards.lua`'s badges); `None` while an
    /// update runs it.
    pub scripts: Option<scripts::FeScripts>,
    /// `data\common\config\credits.txt` for the `credits` provider ([`credits`]).
    pub credits_text: Option<Vec<u8>>,
    /// The store, its DIME and credit packs, and the `gameactions` provider's money-pack fields
    /// ([`crate::game::economy`]).
    pub economy: crate::game::economy::Economy,
    /// The `music` provider and the FE music service's licensed list ([`music`]).
    pub music: music::Music,
    /// The port's own screens' providers (`ava`: the keyboard, the Project Avalanche menu, the credits).
    pub ava: ava::Ava,
    /// The UI manager's input lock count (its +0xED4 → +0xBD0: the FE manager's +0xDC adds one, +0xD8 takes one
    /// away, 0x8237E490 / 0x8237E4A8); the pads' reader (0x82576E58) reads nothing while it is 1 or more.
    pub input_lock: i32,
    /// Seconds since the front end started.
    pub time: f64,
    /// FE updates since the front end started, this one counted at its start ([`FrontEnd::update`]; a frame-state
    /// switch's, [`FrontEnd::switch_update`]): the simulation loop's iterations (`LoopSimulation`, whose 30 Hz step runs
    /// the game's FE update), the clock of the restart's frame-state switches ([`pause::GameRequest::Restart`]).
    pub updates: u64,
    /// The flow's log: screens, nav actions, actions, messages (`[t] what`).
    pub log: Vec<String>,
    /// The packages' flow files taken (`crate::game::port::flow`).
    pub flow: crate::game::port::flow::FlowState,
}

/// The FE manager's screen-change sounds (0x825111F0(from, to)): `menu_select` (2) into the equipment (0x30), and
/// `menu_back` (4) to the main menu from the range screens 0xC / 0x42 / 0xF. To 0x33 it clears the manager's +0x38
/// and plays nothing.
pub fn screen_sound(from: u32, to: u32) -> Option<i32> {
    match (from, to) {
        (_, screens::id::EQUIPMENT) => Some(2),
        (
            screens::id::EXPLORE_RANGE | screens::id::CAMPAIGN_RANGE | screens::id::GLOBAL_RANGE,
            screens::id::MAIN_MENU,
        ) => Some(4),
        _ => None,
    }
}

/// What the front end keeps of the data folder and of its front-end files ([`FrontEnd::with_files`]).
#[derive(Default)]
struct DiscData {
    career: CareerDb,
    rules: Rules,
    tips: loading::Tips,
    hint_records: hint::Records,
    globe: Option<ssx_assets::career::globe::GlobeData>,
    audio_defaults: [(u16, i32); 9],
    popups: popup::Popups,
    scripts: Option<scripts::FeScripts>,
    credits_text: Option<Vec<u8>>,
    songs: Vec<music::LicensedSong>,
    /// The DIME catalogue (`dimecfg.xml`) with the mounted DLC packages' `dimecontentinfo.xml` marks.
    dime: crate::game::economy::dime::Dime,
}

/// The port's DIME over the session's files: the catalogue loader's file (an unreadable or refused one: no category and
/// no record; whether the file was there at all is what the catalogue load hands DIME) and each mounted DLC package's
/// `dimecontentinfo.xml` (FUN_8290AA68, [`crate::game::economy::installed::mark`]) and own `dimecfg.xml` (0x82909A08,
/// [`crate::game::economy::dime::Dime::scan`]).
// PORT(choice): DIME's packages are the mounted DLC folders in the game's mount order, head first; a mod takes no part
// (it has no `dimecontentinfo.xml`; it can replace the loader's `dimecfg.xml` as any file). On the console they were
// the content packages the enumeration 0x8290A788 found (XContentCreateEnumerator), in the order the system's
// enumeration gave them, which no game data sets.
fn dime_of(files: &dyn crate::fs::FileSource) -> crate::game::economy::dime::Dime {
    use crate::game::economy::catalogue::{self, Document};
    use crate::game::economy::dime::{Dime, Package};
    use crate::game::economy::installed;
    let file = files.read(catalogue::PATH).map(|b| Document::parse(&b));
    let packages: Vec<Package> = ssx_assets::content::dlc::active_roots()
        .iter()
        .filter_map(|root| {
            let name = root.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let info = read_bounded(&root.join(installed::FILE), catalogue::MAX_BYTES)?;
            let config = read_bounded(&root.join(catalogue::PACKAGE_FILE), catalogue::MAX_BYTES);
            Some(Package::new(name, info, config.as_deref()))
        })
        .collect();
    // the loader's states 6 and 7 read the file of the session's language at a load (`descriptions::LOCALES`); the
    // port reads the six once here, as it does `dimecfg.xml`: the session's files do not change while it runs
    let descriptions = crate::game::economy::descriptions::LOCALES
        .map(|locale| files.read(&crate::game::economy::descriptions::path(locale)));
    Dime::from_file(file, packages).with_descriptions(descriptions)
}

/// A file's first `max + 1` bytes at most (more than `max` is refused by its reader), none when it cannot be read.
fn read_bounded(path: &std::path::Path, max: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let limit = u64::try_from(max).ok()?.saturating_add(1);
    std::fs::File::open(path).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

impl FrontEnd {
    /// (round modfe2) Whether the entry `entry` of the code-built menu `menu` is shown (no package hides it).
    pub fn shown(&self, menu: &str, entry: &str) -> bool {
        !self.hidden.get(menu).is_some_and(|h| h.contains(entry))
    }

    /// The port's own files have a write waiting or under way on their writers (`settings.json`, `servers.json`, the
    /// profile list's rename): the game's exit waits for them.
    pub fn files_writing(&self) -> bool {
        #[cfg(feature = "net")]
        let servers = self.ava.browser.saver.as_ref().is_some_and(|w| w.writing());
        #[cfg(not(feature = "net"))]
        let servers = false;
        servers || self.ava.options.writer.as_ref().is_some_and(|w| w.writing()) || self.ava.profile.writing()
    }

    /// Waits until the writes of [`Self::files_writing`] are done: a frame on a fixed clock, whose writes end within
    /// it (the game shell's `settle_writers`).
    pub fn settle_files(&self) {
        #[cfg(feature = "net")]
        if let Some(w) = &self.ava.browser.saver {
            w.settle();
        }
        if let Some(w) = &self.ava.options.writer {
            w.settle();
        }
        self.ava.profile.settle();
    }

    // resources (net6)
    /// The riders' and items' records read again from the data folder `big_root` with what is mounted now: a session's
    /// server resources come or go (`modding.md` §5.4: a server's rider is offered in the session's rider select and
    /// named in its lists). The career's records and the rules made from them; the riders' port strings are added at
    /// the next call. The profile is not touched (a session's is put back at its end).
    pub fn reload_riders(&mut self, big_root: &Path) -> Result<()> {
        let career = CareerDb::load(big_root)?;
        let mut rules = career.rules();
        rules.load_badge_texts(big_root)?;
        self.pending_strings.extend(ssx_assets::content::characters::career::port_strings(&career));
        (self.career, self.rules) = (career, rules);
        Ok(())
    }

    /// The front end over the extracted archives, with a profile (its front-end files read from the disc alone).
    pub fn new(big_root: &Path, profile: Profile) -> Result<Self> {
        Self::with_files(&crate::sources::Disc::new(big_root)?, big_root, profile)
    }

    /// The front end with its front-end files — the popups, the credits, the loading screen's database — read through
    /// `files` (the session's layered source: packages, the port's files, the disc; `content.md` §18.2); the career's
    /// records from the data folder `big_root`.
    pub fn with_files(files: &dyn crate::fs::FileSource, big_root: &Path, profile: Profile) -> Result<Self> {
        let career = CareerDb::load(big_root)?;
        let mut rules = career.rules();
        rules.load_badge_texts(big_root)?;
        let attribdb = loading::AttribDb::from_files(files)?;
        let data = DiscData {
            rules,
            tips: loading::Tips::from_db(&attribdb)?,
            hint_records: hint::Records::from_db(&attribdb)?,
            globe: ssx_assets::career::globe::GlobeData::load(big_root).ok(),
            audio_defaults: settings::audio_values(&ssx_assets::sfx::settings::AudioSettings::defaults(
                &ssx_assets::sfx::settings::FeRanges::load(big_root)?,
            )),
            popups: popup::Popups::load(files),
            scripts: Some(scripts::FeScripts::load(big_root, &[])),
            credits_text: credits::read(files),
            dime: dime_of(files),
            songs: music::menu_songs(big_root),
            career,
        };
        let mut fe = Self::of(data, profile);
        fe.ui_drops = crate::game::liveevents::drops::UiDropClass::load(big_root, &fe.career)?;
        Ok(fe)
    }

    /// The front end of `data` with `profile`, before its first frame.
    fn of(data: DiscData, mut profile: Profile) -> Self {
        let DiscData { career, rules, tips, hint_records, globe: globe_data, .. } = data;
        let audio_defaults = data.audio_defaults;
        let pending_strings = ssx_assets::content::characters::career::port_strings(&career).into_iter().collect();
        // the campaign object is built (and started) before the profile's save is read into it
        let campaign_start = globe_data.as_ref().map_or_else(Default::default, |g| {
            let peaks = career.peaks.iter().map(|p| p.key).collect();
            ssx_assets::career::globe::focus::CampaignGlobe::start(&g.ui_drop_order, &peaks, &rules)
        });
        profile.campaign_globe.merge_start(&campaign_start);
        // (an older port save's `unlock_char` riders kept as `equip_unlockables` rows: owned, as the game's insert
        // makes them, `Profile::own_campaign_riders`)
        profile.own_campaign_riders(&rules);
        let snowboards = globe_data.as_ref().map(|g| g.snowboards.clone()).unwrap_or_default();
        let globe_scene = globe_data.map(globe::scene::GlobeScene::new);
        // FMGameRender's init (0x823F5640): the database made and built (0x8249FCC8, 0x824A0C98)
        let drop_db = crate::game::drop_db::DropDb::of(&career);
        FrontEnd {
            career,
            rules,
            profile,
            screen: 0,
            fe_mode: 0,
            game_mode: -1,
            menu_selection: 0,
            boot: boot::BootFlow::new(),
            menu: menu::MainMenu::default(),
            globe: globe::Globe::default(),
            globe_scene,
            drop_db,
            scene_made: false,
            drop_db_post_due: false,
            equipment: equipment::Equipment::default(),
            loading: loading::Loading { tips, ..Default::default() },
            user: user::UserData::default(),
            dimmer: user::Dimmer::default(),
            online_pass: onlinepass::OnlinePass::default(),
            new_game: flow::NewGameHost::default(),
            movie: None,
            movie_queue: Default::default(),
            movie_skip: -1,
            render: movies::RenderLoop::default(),
            movie_stop: false,
            movie_seen: false,
            movie_end: false,
            movie_serial: 0,
            movie_finished_latch: false,
            progression: Default::default(),
            campaign_start,
            launch: None,
            free_ride_drop: None,
            session_rider: None,
            in_drop: false,
            last_success: None,
            current_drop: 0,
            last_result_drop: 0,
            hints: hint::Hints { records: hint_records },
            popups: data.popups,
            saveload: saveload::SaveLoad::default(),
            savemgr: savemgr::SaveManager::default(),
            executable: ssx_physics::executable::Executable::DISC,
            frame_state_due: false,
            frame_state: frame_state::FrameState::default(),
            frame_state_request: None,
            switching: false,
            front_end_pads: frame_state::FrontEndPads::default(),
            startup_pads: frame_state::PadRecords::default(),
            level_pads: frame_state::PadRecords::default(),
            be_loading: false,
            reader_on: true,
            reader_lock: 0,
            movie_frame: 0,
            pause: pause::Pause::default(),
            game_pause: pause::PauseManager::default(),
            simulation: false,
            pads: pads::Pads::default(),
            load_latches: flow::LoadLatches::default(),
            playtime: playtime::Playtime::default(),
            geocache_calls: Vec::new(),
            geotag_prices: None,
            change_gear: false,
            quit_to_main_menu: false,
            hud_ready_seen: false,
            camera_type: None,
            camera_restore: None,
            level_start: flow::LevelStart::default(),
            fader: fade::Fader::default(),
            fader_by_ride: false,
            network_session: false,
            range_movies: Default::default(),
            menu_focus: Default::default(),
            qol: Default::default(),
            button_icons: Default::default(),
            hidden: Default::default(),
            pending_strings,
            withheld_popups: Vec::new(),
            loop_fade_in: false,
            busy: busy::BusyIcon::default(),
            post_race: postrace::PostRaceMenu::default(),
            explore_list: explore::ExploreList::default(),
            quick_track: quicktrack::QuickTrack::default(),
            ui_drops: crate::game::liveevents::drops::UiDropClass::default(),
            awards: awards::Awards::default(),
            snowboards,
            revived: Vec::new(),
            recommend: recommend::Recommend::default(),
            level_lost: level_lost::LevelLost::default(),
            quit_back: quit_back::QuitBack::default(),
            settings: settings::Settings::default(),
            unlocks: Vec::new(),
            results_hint_wait: false,
            unlocks_hint_wait: false,
            requests: Vec::new(),
            ui_sounds: Vec::new(),
            messages: Vec::new(),
            audio_defaults,
            audio_store: audio_defaults,
            publish: Vec::new(),
            game_actions: Vec::new(),
            notifications: Default::default(),
            tutorial_pause: Default::default(),
            tutorial_ui: false,
            badges: Default::default(),
            friends: Default::default(),
            friend_screen: Default::default(),
            wall_menu: Default::default(),
            counters: Default::default(),
            server_activity: None,
            signin: Default::default(),
            results_run: None,
            level_messages: Vec::new(),
            race_interface: None,
            restart_reports: Default::default(),
            hub_status: 0,
            hub_logged_in_once: false,
            locker: Vec::new(),
            record_posts: Vec::new(),
            feed: Default::default(),
            boards: Default::default(),
            live_event_saves: 0,
            live_ride: Vec::new(),
            live_calls: Vec::new(),
            raceresults: raceresults::RaceResults::default(),
            explore_reposts: 0,
            live_posts: Vec::new(),
            globe_selection: crate::game::liveevents::screen::Selection::Other(0),
            live_request: 0,
            drop_start_done: false,
            welcome: Default::default(),
            exit_save: false,
            badge_progress: Default::default(),
            badge_awards: 0,
            achievements: Default::default(),
            achievement_notices: Default::default(),
            friend_events: Default::default(),
            event_riders: Default::default(),
            event_join: Default::default(),
            event_entry: Default::default(),
            event_share: Default::default(),
            achievement_mirror: Default::default(),
            achievements_changed: false,
            ride_stats: None,
            scripts: data.scripts,
            credits_text: data.credits_text,
            economy: crate::game::economy::Economy::new(data.dime),
            music: music::Music::with_songs(data.songs),
            ava: ava::Ava::default(),
            input_lock: 0,
            time: 0.0,
            updates: 0,
            log: Vec::new(),
            flow: Default::default(),
        }
    }

    /// A front end over no game data (a test's): `career` with its rules, a new profile.
    #[cfg(any(test, feature = "testkit"))]
    pub fn without_data(career: CareerDb) -> Self {
        Self::of(DiscData { rules: career.rules(), career, ..Default::default() }, Profile::new())
    }

    pub fn note(&mut self, what: impl AsRef<str>) {
        // a line may quote a package's, a server's or a player's text: escaped and bounded (`ssx_core::text`)
        self.log.push(format!("[{:7.2}] {}", self.time, ssx_core::text::Text::new(what.as_ref())));
    }

    /// The FE update's mode slot after the fader (0x82399330): with FE+0x1FCE clear (`0x8239954C`…`0x82399554`; set,
    /// the update polls the commit 0x82393940 instead, [`flow::commit_poll`]) and a game mode (`0x82399578`), its slot
    /// +0x48 (`0x823995B8`) — in game mode 3 the live event manager's 0x8242C148 (its clock and its online notice),
    /// handed over right after the update's head, before the providers ([`crate::game::liveevents::front::calls`]).
    /// Modes 0 to 2's, 0x824833E8 (the Explore leaderboard), is the HUD feed's (`crate::game::feed`).
    pub fn mode_meta_update(&mut self) {
        if !self.load_latches.commit_due && self.game_mode == 3 {
            self.live_calls.push(crate::game::liveevents::front::Call::MetaUpdate);
        }
    }

    /// `FlowManager_SetGameMode` 0x8257B450 (the flow's +0x10734): another mode posts `FEModeChangedMessage`
    /// (0xBE151E85 {old, new} on `[0x8391B984]`, `0x8257B47C`…`0x8257B49C`) before the store (`0x8257B4A0`), whose FE
    /// meta manager handler 0x82383A40 calls the old mode's slot +0x54 (`0x82383A98`; none for −1): game mode 3's, the
    /// live event manager's 0x82425900, reaches only the online data cache ([`EventCache::leave`]); modes 0 to 2's
    /// (0x82437338, the word +0x54 of the vtables 0x82024708 / 0x820287F8 / 0x8202CF80) only returns.
    ///
    /// [`EventCache::leave`]: crate::game::liveevents::cache::EventCache::leave
    pub fn set_game_mode(&mut self, env: &mut FeEnv, mode: i64) {
        if mode == self.game_mode {
            return;
        }
        if self.game_mode == 3 {
            self.note(format!("FEModeChangedMessage {{3, {mode}}} → 0x82383A40: slot +0x54 (0x82425900)"));
            let notifications = env.ridernet.notifications().clone();
            env.live_events.0.leave(env.ridernet.online(), &notifications);
        }
        self.game_mode = mode;
    }

    /// The pause manager's update, first in a game frame (0x823D2DF0 → 0x82373B68; [`pause::PauseManager`]):
    /// `Some(paused)` holds or releases the ride (0x823D2590 / 0x823D2D40).
    pub fn pause_step(&mut self) -> Option<bool> {
        let edge = self.game_pause.update();
        if let Some(paused) = edge {
            let reasons: Vec<usize> = (0..pause::reason::COUNT).filter(|&r| self.game_pause.active[r]).collect();
            self.note(format!("pause manager: {} (reasons {reasons:x?})", if paused { "paused" } else { "running" }));
        }
        edge
    }

    /// Message 0xFCCD4EB8 {kind} → 0x82407650: 1 `HintTutorial` {1}, 0 / 2 `PopupTutorial` {kind}, 5 `PopupObjective`,
    /// 7 `PopupNone`, else nothing (0x82407468 → 0xAC100001).
    pub fn popup_message(&mut self, kind: i32) {
        self.messages.push(FeMessage::HintShown(kind));
        let number = |n: i32| ActionParam { number: f64::from(n), ..Default::default() };
        let action = match kind {
            1 => ("HintTutorial", number(1)),
            0 | 2 => ("PopupTutorial", number(kind)),
            5 => ("PopupObjective", ActionParam::default()),
            7 => ("PopupNone", ActionParam::default()),
            _ => return,
        };
        self.game_actions.push((action.0.to_string(), action.1));
    }

    /// Message 0x425A6A5C (posted after every hide-and-show of the friends screen, 0x8261B948): its one listener, the
    /// game sim's action queue (`FGGameSim`+0xED8, built once with the game sim by 0x82381FA0 → 0x8240CD58), runs
    /// 0x82407DB8 → 0x82407468 with the wall menu's refresh and the value 0 (→ 0xAC100001). The payload is not read.
    pub fn wall_refresh_message(&mut self) {
        self.game_actions.push((wallmenu::REFRESH.to_string(), ActionParam::default()));
    }

    /// The FE manager's play-sound (+0x88 = 0x824048E0): message 0xA80A89B7 `{id}` (`audio.md` §15.3), from
    /// `A_AudioPlaySFX` (0x825F2D78), `A_AudioPlayPopupSFX` (0x8261E178) and the settings' toggles (0x825C0C48).
    pub fn play_sound(&mut self, id: i32) {
        match ava::intro::sound(self, id) {
            ava::intro::Sound::Play => {}
            ava::intro::Sound::Hide => {
                self.note(format!(
                    "FE manager play-sound {id}: the start screen's prompt, under the intro: not played"
                ));
                return;
            }
            ava::intro::Sound::Hold => {
                ava::intro::hold_sound(self, id);
                self.note(format!("FE manager play-sound {id}: under the intro, held for its hand-over"));
                return;
            }
        }
        self.note(format!("FE manager play-sound {id} (message 0xA80A89B7)"));
        self.ui_sounds.push(id);
    }

    /// `GoToScreen` (0x825A15E8): the breadcrumb title (`BREADCRUMB_Screen` 0x33), the current screen, the nav event;
    /// screens 0x41 / 0x40 / 0x33 also post 0x576B3006 (`unk`).
    pub fn go_to_screen(&mut self, env: &mut FeEnv, screen: u32) {
        let Some(event) = screens::nav_event(screen) else {
            self.note(format!("GoToScreen({screen:#x}): no nav event"));
            return;
        };
        self.go_to_screen_by(env, screen, event);
    }

    /// `GoToScreen` with another nav event for the screen: the port's front-end layer opens the Project Avalanche menu
    /// where the game opens its main menu (screen 2), with the screen's own bookkeeping.
    pub fn go_to_screen_by(&mut self, env: &mut FeEnv, screen: u32, event: &str) {
        if screens::writes_breadcrumb(screen) {
            let key = screens::SCREENS[screen as usize].2;
            let text = env.loc.text(key);
            env.values.set_str(0x33, text);
        }
        if let Some(id) = screen_sound(self.screen, screen) {
            self.play_sound(id);
        }
        self.set_screen(screen);
        globe::scene_screen(self, env);
        env.nav_events.push(event.to_string());
        self.note(format!("GoToScreen({screen:#x}) → {event}"));
    }

    /// The current screen becomes `screen`: every change of it ([`Self::go_to_screen`], the screens that name themselves
    /// in their activation), so what belongs to a visit of one screen ends with the visit, whatever ended it.
    // maps (M8b)
    pub(crate) fn set_screen(&mut self, screen: u32) {
        self.equipment.screen_changes(self.screen, screen);
        self.quit_back.screen_changes(screen);
        self.screen = screen;
    }

    /// A provider constructed: the factory 0x82596848 makes one when a view model that names it loads and no loaded
    /// view model holds it (a held one only counts another reference); the last release destroys it. `values`: what a
    /// constructor reads of the UI values.
    pub fn construct(&mut self, values: &UiValues, provider: &str) {
        match provider {
            "globe" => globe::construct(self),
            "onlinepass" => onlinepass::construct(self),
            // the provider's constructor 0x825F3920: its money-pack fields
            "gameactions" => crate::game::economy::moneypack::construct(self),
            "customevent" => globe::custom_event::construct(self, values),
            raceresults::PROVIDER => raceresults::construct(self),
            // the notification provider's constructor (0x825D5618): no kind asked for, none out (+0xB0 = 0,
            // +0xAC = −1); a view model loaded while another holds it keeps both
            "notification" => {
                let n = &mut self.notifications;
                (n.request, n.current, n.live) = (0, None, true);
            }
            _ => {}
        }
    }

    /// The port's part of the achievements after the manager's update (round rnachieve1): each id unlocked for the
    /// first time marks the record for its write and the account's mirror and is queued as a notice (while the
    /// Options' "Achievement Notices" is on); the notices move on; the mirror's frame, its merge marking the write.
    fn achievements_port_update(&mut self, env: &mut FeEnv, dt: f32) {
        let notices_on = self.ava.options.kept.achievement_notices;
        for id in self.achievements.take_new() {
            self.achievements_changed = true;
            self.achievement_mirror.unlocked();
            if notices_on {
                self.achievement_notices.push(id);
            }
            self.note(format!("achievement {id:#04x} unlocked (recorded beside the profile)"));
        }
        self.achievement_notices.update(dt, notices_on);
        let me = env.ridernet.me().map(|u| u.id);
        let synced = self.achievement_mirror.update(dt, env.ridernet.online(), me, &mut self.achievements.unlocked);
        match synced {
            crate::game::achievements::mirror::Synced::Nothing => {}
            crate::game::achievements::mirror::Synced::Merged { added, changed } => {
                self.achievements_changed |= changed;
                self.note(format!("achievements: the account's set merged ({} new here)", added.len()));
            }
            crate::game::achievements::mirror::Synced::Failed(why) => {
                self.note(format!("achievements: the account's sync failed ({why}); sent again later"))
            }
        }
    }

    /// Whether the achievements record changed since the last take: the host writes it beside the profile.
    pub fn take_achievements_changed(&mut self) -> bool {
        std::mem::take(&mut self.achievements_changed)
    }

    /// One FE update with nothing between its parts: [`FrontEnd::update_head`], [`FrontEnd::update_head_ops`],
    /// [`FrontEnd::update_head_rest`], [`FrontEnd::ride_frame_input`], then [`FrontEnd::update_providers`] (a host with
    /// no HUD and no managers: the tests). [`crate::game::GameUi`] runs the parts itself, with the online manager's
    /// update before them, the OpProcessor's online ops and the online geotag manager's update between the first three,
    /// the live events' cache tick after the head, the managers' calls after each and the HUD's providers before the
    /// front end's.
    pub fn update(&mut self, env: &mut FeEnv, dt: f64) {
        let head = self.update_head(env, dt);
        let head = self.update_head_ops(env, dt, head);
        let head = self.update_head_rest(env, dt, head);
        self.ride_frame_input(env);
        self.update_providers(env, dt, head);
    }

    /// The front end's frame (`FSGameSimulationFE`'s 0x823D4C80; `r06a-x23-frame-update-order.md` §1.2, §7) up to the
    /// online geotag manager's update in `FMMetaManager_Update`: the globe's busy test (§7 row 2), `FMGameScripting`
    /// and `FMMetaManager_Update` (row 4) up to its StoreManager's update (`meta_update_first`, `fe::meta`). Row 1's
    /// two systems (`FMAttribSys` 0x824015D8, `FMDatabase` 0x824C0288) have no port counterpart; row 3, the frame's
    /// pads (0x8237E478 / 0x823D40B8 / 0x8237E468), is the host's frame state step before this (`frame_state::step`,
    /// which reads the globe's busy test itself, not the +0x10738 it sets); the rest of the head is
    /// [`FrontEnd::update_head_rest`]. In the level's loading branch the level's start in its place
    /// ([`FrontEnd::level_loading`]: `level_loading_first`, `fe::meta`).
    pub fn update_head(&mut self, env: &mut FeEnv, dt: f64) -> UpdateHead {
        self.time += dt;
        self.updates += 1;
        if self.level_loading() {
            self.level_loading_first(env, dt);
            return UpdateHead { held: self.movie.is_some() };
        }
        // the flow manager's +0x10738 set, cleared while the globe entity is busy (0x823F4468 at 0x823D4CF4)
        self.globe.advance_free = !self.globe_scene.as_ref().is_some_and(|s| s.entity_busy());
        // `FMGameScripting`'s slot +0x14 (set A, at 0x823D50E8)
        scripts::update(self, env, dt as f32);
        // (the movie manager's skip countdown, `FMMovie`'s slot +0x14 0x823FB648, is the render loop's:
        // [`FrontEnd::render_frame`])
        let held = self.movie.is_some();
        // `FMMetaManager_Update` at 0x823D50FC up to the save library's update; its OpProcessor's pass (0x823994C4)
        // runs the online ops in the host (`GameUi::op_processor_pass`), then [`FrontEnd::update_head_ops`]
        self.meta_update_first(env, dt);
        UpdateHead { held }
    }

    /// `FMMetaManager_Update` from its OpProcessor's pass (0x823994C4) to its StoreManager's update (0x823994E4): the
    /// pass's ends the front end takes, the activity manager's and the StoreManager's updates (`meta_update_ops`). In
    /// the level's loading branch the pass's ends alone (`level_loading_ops`).
    pub fn update_head_ops(&mut self, env: &mut FeEnv, dt: f64, head: UpdateHead) -> UpdateHead {
        if self.level_loading() {
            self.level_loading_ops(env);
        } else {
            self.meta_update_ops(env, dt);
        }
        head
    }

    /// The head after the online geotag manager's update: the rest of `FMMetaManager_Update`
    /// (`meta_update_second`, `fe::meta`; none in the level's loading branch, whose step has no geotag manager's update
    /// either), then the calls before the FE manager's update (X23 §7 rows 4 and 5).
    pub fn update_head_rest(&mut self, env: &mut FeEnv, dt: f64, head: UpdateHead) -> UpdateHead {
        if !self.level_loading() {
            self.meta_update_second(env, dt);
        }
        // then 0x82393D00 (0x823D5104): with meta+0x1FCC clear (`flow`'s message 0x54C8F0F4 has no poster) the unread
        // byte 0x838F1E34 set and, on the action 0x10, the geotag manager's press 0x82449338, which places only in a
        // level (the ride's, `ssx_physics` geotags); 0x82383528 (0x823D5110): the live events' cache tick 0x82417E68
        // (the host's after this part, `GameUi::cache_tick`) and the new friends' notice (0x82412858 … 0x82412868; the
        // port's right after the friends' poll whose count it reads, `ridernet::friends::frame`); 0x82380D30
        // (0x823D5120): the game's START handling ([`FrontEnd::ride_frame_input`], after the cache tick)
        // the UI manager's reader (0x82576E58, first in the providers' update 0x82576F38) takes the input lock as the
        // head left it (the cache tick and 0x82380D30 between them take none); a provider's lock (the music's,
        // 0x825D9DC0) counts from the next update
        self.reader_lock = self.input_lock;
        head
    }

    /// The calls after the head that read the frame state's pads, before the FE manager's update. In the level's state
    /// past its loading branch ([`FrontEnd::be_loading`] clear: `FSGameSimulationBE_Step` 0x823D2DF0 with +0x21 clear)
    /// the tutorial manager's update ([`tutorial_pause::manager_update`], 0x823D3168), then the ride's frame
    /// (0x823D1B10 at 0x823D31C8 → 0x823D18B8): its parts before the FE manager's update are the ride's and the sound's
    /// but 0x82380D30 (0x823D1A70) with the step's four records (BE+0x2C, [`FrontEnd::level_pads`]). In the front end's
    /// and the startup states 0x82380D30 alone (0x823D5120, 0x823D5F80) with theirs. In the loading state and the
    /// level's loading branch (0x823D2E54…0x823D2F7C) neither.
    pub fn ride_frame_input(&mut self, env: &mut FeEnv) {
        use frame_state::FrameState;
        let start = match self.frame_state {
            FrameState::Startup => self.startup_pads.start_pressed(),
            FrameState::FrontEnd => self.front_end_pads.records.start_pressed(),
            FrameState::Level if !self.be_loading => {
                tutorial_pause::manager_update(self);
                // PORT(choice): while a network session's chat entry or quick chat is open (the port's own chat,
                // `ava::session::chat`) START is the entry's and does not reach 0x82380D30's pause; the console had no
                // chat in a level.
                self.level_pads.start_pressed() && !self.chat_holds_start()
            }
            FrameState::Level | FrameState::Loading => return,
        };
        pause::game_input(self, env, start);
    }

    /// A network session's chat entry or quick chat is open (`ava::session::chat::held`, the `net` feature).
    pub(crate) fn chat_holds_start(&self) -> bool {
        #[cfg(feature = "net")]
        return ava::session::chat::held(self);
        #[cfg(not(feature = "net"))]
        false
    }

    /// The FE manager's update 0x8237E4C0 (0x823D5138): unless the movie manager holds a movie (0x823F93F8 at
    /// 0x8237E550) its providers (0x8237E5B4 → 0x82576F38 → 0x82575788) — the HUD's before these, the globe provider's
    /// after them (the host's, `GameUi::fe_update`) — then the port's own screens. The globe entity's update and the FE
    /// music service's (0x823D5150, 0x823D5174) follow it in the host.
    pub fn update_providers(&mut self, env: &mut FeEnv, dt: f64, head: UpdateHead) {
        let fe = !self.movie_queued();
        if fe {
            boot::update(self, env, dt);
            menu::update(self, env);
            user::update(self, env);
            user::feed_update(self, env);
            onlinepass::update(self, env);
            // the `gameactions` provider's update 0x825F14B0
            crate::game::economy::moneypack::update(self, env);
            // the `raceresults` provider's update 0x825CBC38
            raceresults::update(self, env, dt);
            unlocks::update(self, env);
            loading::update(self, env, dt);
            equipment::update(self, env);
            pause::update(self, env);
            tutorial_pause::update(self, env);
            notify::update(self, env);
            music::update(self, env);
            wallmenu::update(self, env);
        }
        // the port's screens (their layer on, the `net` feature): the server browser's questions and answers, the
        // keyboard's player name
        #[cfg(feature = "net")]
        if self.ava.hub.on {
            ava::browser::update(self, env);
            ava::options::update(self, env);
            // a network session's level: the chat's keyboard answer and rows, the Players screen's rows
            ava::session::chat::update(self, env);
            ava::session::standings::update(self, env);
            ava::session::players::update(self);
        }
        // the port's `settings.json` writer's answers (the Options', the name prompt's saves)
        ava::options::saved(self, env);
        // the game's RiderNet: the friends, the online values, the sign-in from the offline gate and RiderNet's row
        if self.ava.hub.on {
            ava::ridernet::update(self, env);
            ridernet::event_join::frame(self, env, dt as f32);
            ridernet::event_share::frame(self, env, dt as f32);
            ridernet::event_entry::front::frame(self, env, dt as f32);
            ava::events::update(self, env, dt);
        }
        // maps (M8b): the Maps page's refusal popup
        ava::maps::update(self, env);
        // the packages' menus: the keyboard's entries, the message popup
        ava::mods::update(self, env);
        // the quit's loading screen's way out: its prompt with the port's layer (round rnloadabort1)
        quit_back::update(self, env);
        // the port's own per-update hooks, which have no console counterpart, after the console's rows: the
        // achievements' notices and the account's mirror (round rnachieve1) of the ids the manager's update (0x823993F0,
        // `fe::meta`) unlocked in this update's head
        self.achievements_port_update(env, dt as f32);
        // the flows have now had an update with this movie in the manager: an end the host reported before that
        // update (`movie_finished`) is taken
        if head.held && self.movie.is_some() {
            self.movie_seen = true;
            if std::mem::take(&mut self.movie_end) {
                self.movie_finished(env);
            }
        }
    }
}

/// What [`FrontEnd::update_head`] hands [`FrontEnd::update_providers`]: whether the movie manager held a movie when
/// the update began (the movie's end the host reported waits for an update with the movie in the manager).
#[derive(Clone, Copy, Debug)]
pub struct UpdateHead {
    held: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_changes_play_their_sounds() {
        assert_eq!(screen_sound(screens::id::MAIN_MENU, screens::id::EQUIPMENT), Some(2));
        for from in [screens::id::EXPLORE_RANGE, screens::id::CAMPAIGN_RANGE, screens::id::GLOBAL_RANGE] {
            assert_eq!(screen_sound(from, screens::id::MAIN_MENU), Some(4));
        }
        assert_eq!(screen_sound(0x10, screens::id::MAIN_MENU), None);
        assert_eq!(screen_sound(screens::id::MAIN_MENU, screens::id::EXPLORE_RANGE), None);
    }
}
