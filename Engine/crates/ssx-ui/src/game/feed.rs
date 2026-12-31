//! The simulation → the UI table (`Docs/research/hud.md` §2.2): what the score manager copies to the HUD values
//! (`ScoreManager_FeedHud` 0x824C8DB0 from `ScoreManager_Update` 0x824CE910; the rider values by the ids of
//! 0x82130BE8), the course heights (0x82387670), the trick messages' combo values and trick list (0x824CA078,
//! 0x824CD8E8 → 0x824C98B8), the finish message (0x824CBC08) and the splits callout (0x824CB7C0), from `ssx_physics`
//! state.

use ssx_physics::death::HintWrites;
use ssx_physics::event::{Course, EventState, EventType, HudFeedCalls};
use ssx_physics::objectives::Name;
use ssx_physics::rider::{RiderState, World};

/// `USER_gamertag` (UI 0x22B), written at the sign-in (0x82393A18).
const USER_GAMERTAG: u16 = 0x22B;
use ssx_physics::scoring::{RecordKind, TrickRecord};
use ssx_physics::session::tombstones::Tombstones;
use ssx_physics::session::{Execution, Session};

use super::GameUi;
use super::hud::HudMessage;
use super::hud::billboards::{Camera, Ghost, ghost_list, tombstone_list, tombstone_points, wingsuit_timer_pos};
use super::hud::trick::ComboEnded;
use super::leaderboard::{ExploreLeaderboard, RaceEntrant, TrickBot, TrickStandings, race_update};
use super::loc::Localization;
use super::tricks::{TrickRecordView, trick_name};
use super::values::{SplitsCallout, UiValue, UiValues, id};

/// The named flag `cold_drop.lua` sets (`DO_SetTemporaryNamedFlag("ColdDrop", true)`), the race start's thermal switch.
const COLD_DROP_FLAG: &str = "ColdDrop";

/// `ScoreManager_OnMsgTriggerRaceStart` 0x824CA220 at every race start (0x824CA270…0x824CA330), the only writer of
/// either value: `HUD_IsThermalRequired` (UI 0x109) is the named flag `ColdDrop` (the flag store 0x440F4E8E's check,
/// vtable +0x10 0x823E25A0, on the name at 0x8202DB54) and `HUD_IsDeathPermanent` (UI 0x103) the player's
/// `BLN_IsDeathPermanent` (game state 0x1F through the score manager's +0x90, vtable +0xC; `permanent_death.lua`).
/// The meters (0x825E5C88) give a cold drop the thermal bar and a permanent-death drop the armour bar — the health
/// once the armour is gone, from the start without an armour item — whether the item is worn or not.
pub fn race_start_survival_values(values: &mut UiValues, cold_drop: bool, death_permanent: bool) {
    values.set_bool(id::IS_THERMAL_REQUIRED, cold_drop);
    values.set_bool(id::IS_DEATH_PERMANENT, death_permanent);
}

/// The value `ScoreManager_Update` writes last to `NIS_IsActive` (UI 0x1B7, 0x824CEB28…0x824CEB50): the player's
/// `BLN_NisActive` (entity bool 0x83) — the session's NIS, or the level's start (`SF_GameLoop`'s default start).
pub fn nis_is_active(s: &RiderState, x: &Session) -> bool {
    x.flow.nis_active || s.start.is_some()
}

/// The `fe_trickhud` class (attribdb.vlt; FNV-1 of the name) and the collection its readers take (the word at
/// 0x837EC98C).
pub const TRICKHUD_CLASS: u32 = 0x4C4C_01E9;
pub const TRICKHUD: u32 = 0x25CA_592B;
/// Its field the HUD's (Super) Tricky warning reads (Float; the word at 0x837EC964).
pub const TRICKY_WARN: u32 = 0x3F39_C38F;

/// The (Super) Tricky warning time (ticks; 120 on the disc) as `fe_trickhud` 0x25CA592B holds it in the data folder's
/// database: `HUD_AwesomeWarnTier` is 1 while the timer is above 0 and at most this (0x824C2308, from
/// `ScoreManager_FeedHud` 0x824C9228). A missing collection or field reads 0 (0x8313F3E0 / 0x82EAA0D8).
pub fn tricky_warn_ticks(big_root: &std::path::Path) -> anyhow::Result<f32> {
    ssx_assets::vault_db::with_all_db(big_root, |db| {
        if db.find(TRICKHUD_CLASS, TRICKHUD).is_none() {
            return Ok(0.0);
        }
        let field = db.field(TRICKHUD_CLASS, TRICKHUD, TRICKY_WARN)?;
        match field.and_then(|f| ssx_assets::vault_db::single(&f.data)) {
            None => Ok(0.0),
            Some(ssx_formats::attrib::Value::Float(t)) => Ok(*t),
            Some(v) => anyhow::bail!("fe_trickhud {TRICKHUD:#010x} field {TRICKY_WARN:#010x}: {v:?} is no Float"),
        }
    })
}

/// The picture the race leaderboard's query 0x824CB548 gives a racer of kind 1 (a bot, an explore racer):
/// `assets\gamertagIcons\%s.dds` with its character's name lower-cased.
pub fn character_picture(name: &str) -> String {
    format!("assets\\gamertagIcons\\{}.dds", name.to_ascii_lowercase())
}

/// The record as the HUD's names read it.
pub fn record_view(r: &TrickRecord) -> TrickRecordView {
    TrickRecordView {
        kind: r.kind as i32,
        trick: u32::from(r.trick_id.value()),
        flips_fwd: r.flips_fwd,
        flips_bwd: r.flips_bwd,
        interaction: r.interaction,
        tier: u32::from(r.tier),
        tweaked: r.tweaked,
        awesome: r.awesome,
        super_awesome: r.super_awesome,
        nose_press: r.nose_press,
        goofy: r.goofy,
        duplicate: r.duplicate,
        spin_fs: r.spin_fs_deg,
        spin_bs: r.spin_bs_deg,
        distance: r.distance,
        time: r.trick_time,
    }
}

/// What the feed remembers between updates: the score manager's trick record (+0x280, the last
/// `MsgScoreTrickUpdate`) and combo list (+0x270…+0x274).
#[derive(Clone, Debug, Default)]
pub struct HudFeed {
    /// The combo's records, oldest first.
    combo: Vec<TrickRecord>,
    record: TrickRecord,
    finish_posted: bool,
    /// The ready loop's objectives ran (`default_track_specific_objectives.lua`: each waits for
    /// `BLN_IsNisReadyLoop` and ends — once per level).
    ready_loop: bool,
    /// The FE meta manager's +0xF53: set by the first `MsgTriggerRaceStart` (0x82399DA8), cleared by the results
    /// (0xD157D318 → 0x82399C80) and the failed results (0x8E48348C → 0x82396070).
    race_started: bool,
    /// The score manager's state at the last update (a survive loop's outro hides the HUD on its start).
    event_state: EventState,
    /// The live Explore leaderboard (its entries: the drop's medal ghosts).
    pub explore: ExploreLeaderboard,
    /// The game camera of the frame (the billboards' and the wingsuit timer's projection; `None` headless).
    pub camera: Option<Camera>,
    /// The racers `HUD_GhostList` 0x8253C7C8 names this frame; `None`: it does not run (the ghost manager's +0x1E8
    /// clear, `ssx_physics::session::bots::GhostLatches::hud_list`), UI 0xFB keeps its last list.
    pub ghosts: Option<Vec<Ghost>>,
    /// The rider's asset name (the signature trick's key).
    pub rider: String,
    /// The rival ghosts as the score manager's racers (the race leaderboard's entries when the session has no
    /// bots), set by the driver each update.
    pub ghost_racers: Vec<RaceEntrant>,
    /// `character` key → `TXT_RIDER_*_NAME` (attribute 0xC068AC7B): the bots' names (0x824CB548, kind 1).
    pub rider_titles: std::collections::BTreeMap<u32, String>,
    /// A trick event's standings against its bots (0x824CD2A0: the score manager's +0x340… / +0x354… slots).
    pub trick: TrickStandings,
    /// A network session's round (phase 3): the racer slots' riders as the server's standings have them; the HUD's
    /// leaderboards rank the player and them (`super::session_board`) instead of the event's own boards.
    pub session: Option<super::session_board::SessionHud>,
    /// The level's course heights in the table (`FUN_82387670`): once per level, because one value table outlives
    /// every level of a session ([`CourseHeights`]).
    heights: CourseHeights,
    /// The score manager's `ScoreManager_FeedHud` calls as last copied ([`Self::score_manager_feed`]); `None` before
    /// the first copy.
    fed: Option<HudFeedCalls>,
    /// The (Super) Tricky warning time ([`tricky_warn_ticks`]).
    tricky_warn: f32,
    /// The racers' pool entities' names as the notified players' records last bound them ([`Self::pool_names`]).
    pool_names: [Option<String>; ssx_physics::session::bots::spawner::ENTRIES],
}

impl HudFeed {
    /// The feed of the level's rider `rider`; `tricky_warn` the warning time ([`tricky_warn_ticks`]).
    // PORT(choice): the feed takes `fe_trickhud` 0x3F39C38F once with the level, where 0x824C2308 reads it from the
    // database in every frame: a read here decodes the vault files; the value is the same while the level's packages
    // stay mounted.
    pub fn new(rider: &str, tricky_warn: f32) -> Self {
        HudFeed { rider: rider.to_string(), tricky_warn, ..Default::default() }
    }

    /// One simulation update's copy into the UI table (`ui.values`) and the HUD's messages.
    pub fn feed(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session, world: &World, e: Option<&Execution>) {
        // the course heights (0x82387670 at the drop's load)
        self.write_course_heights(ui, x.event.setup.course);
        ui.gear = world.survival.slots;
        // `default_track_specific_objectives.lua`'s ready-loop objectives (`DO_NisPrompt`, `DO_BoostNotification`,
        // `DO_NisTitle`) run once; a survive loop's message 0x78669743 restarts the level's set (0x82377380 →
        // 0x824DA170).
        if e.is_some_and(|e| e.event.looped) {
            self.ready_loop = false;
            // … and the score manager's loop (0x824CBDB0, state 4 → 5; `fe::flow::survive_loop`) with the descent it
            // carries
            let (loops, descent) = (x.event.loops, x.event.descent_mm(s.score.descent));
            ui.fe_call(|fe, env| super::fe::flow::survive_loop(fe, env, loops, descent));
        }
        // the objectives' `DO_FadeOut` / `DO_FadeIn` of this update (0x824DE310 / 0x824DE360: `DoFadeMessage` {2 / 3,
        // seconds, delay}) to the game's fader (`fe::fade`; the outros' fades)
        if let Some(o) = x.objectives.as_ref() {
            for (_, effect) in o.effects.get(x.effects_from..).unwrap_or(&[]) {
                if let ssx_physics::objectives::Effect::Fade { fade_out, seconds, delay } = effect {
                    let kind = if *fade_out { super::fe::fade::FADE_OUT } else { super::fe::fade::FADE_IN };
                    if let Some(fe) = ui.fe.as_mut() {
                        fe.fade_message(kind, *seconds, *delay);
                    }
                }
            }
        }
        let ready = s.start.as_ref().and_then(|l| l.intro.as_ref()).is_some_and(|i| i.in_ready_loop());
        if ready && !self.ready_loop {
            ready_loop_objectives(ui, x.event.loops);
            self.ready_loop = true;
        }
        // `MsgTriggerRaceStart` → 0x8237E848: the NIS prompt and the boost notification off, the meters on.
        if e.is_some_and(|e| e.race_start) {
            ui.values.set_bool(id::NIS_PROMPT_ACTIVE, false);
            ui.values.set_bool(id::BOOST_NOTIFICATION_ENABLED, false);
            ui.values.set_bool(id::METERS_ACTIVE, true);
            // … and the FE meta manager's handler of the same message (0x82399DA8): a survive loop's message taken off
            // (0xD2, 0xD1), on the first start 0x1ED and 0x188 false, then the drop's HUD elements on (0x8238BB00; the
            // HUD came up under the intro NIS with every element off, `hud::set_hud_shown`)
            if ui.values.bool(id::HUDMESSAGE_IS_SURVIVAL_LOOP_MSG) {
                ui.values.set_bool(id::HUDMESSAGE_IS_SURVIVAL_LOOP_MSG, false);
                ui.values.set_bool(id::HUDMESSAGE_IS_ENABLED, false);
            }
            // the score manager's handler (0x824CA220): the meters' survival switches, read live at every start …
            let cold_drop = x.objectives.as_ref().is_some_and(|o| o.runner.flags.check(&Name::new(COLD_DROP_FLAG)));
            race_start_survival_values(&mut ui.values, cold_drop, world.survival.death_permanent);
            // … then 0x824C17B0: the bot list rebuilt, the standings' slots zeroed (every start).
            self.trick.reset(x.bots.as_ref().map_or(0, |b| b.bots.len()));
            if !self.race_started {
                // the profile's stopwatch started (0x823675E0 at 0x82399E34), then +0xF53 set (0x82399E40)
                if let Some(fe) = ui.fe.as_mut() {
                    fe.playtime.race_start(super::fe::playtime::time_base());
                }
                self.race_started = true;
                // the game mode's vtable +0xC (0x823833A8 at 0x82399E90, the slot at 0x82399EBC): Explore's, World
                // Tour's and free ride's 0x8247F2D8 → 0x8247C088 (the live board's place and the race board's values
                // start over, a pending splits callout dropped); the Global Events' (game mode 3, the vtable 0x8201E838)
                // 0x8241D4B0
                if ui.fe.as_ref().is_some_and(|f| f.game_mode == 3) {
                    ui.live_race_start();
                } else {
                    // 0x8247F2D8 clears the mode's +0xB41A / +0xB41B first (0x8247F308, 0x8247F30C)
                    if let Some(fe) = ui.fe.as_mut() {
                        super::records::restart::race_start(fe);
                    }
                    self.explore.race_start(&mut ui.values);
                    // then GameModeUtil (0xB9E6C335, 0x8247F314 … 0x8247F334) and its 0x824AB508 (0x8247F338)
                    let drop = ui.nav.drop_key;
                    super::fe::globe::panel::race_start_fee(ui.fe.as_mut(), &mut ui.values, drop);
                }
                // then its vtable +0x14 (0x82399EEC after +0xC at 0x82399EBC): the geocache manager's drop setup
                // (0x824461E0: `GeoCacheDisplayed`, the equipped item +0xBDF8 / +0xBE1C)
                ui.geotag_race_start();
                ui.values.set_bool(id::RESULT_SCREEN_DATA_READY_FOR_PUBLISH, false);
                ui.values.set_bool(0x188, false);
            }
            let drop = ui.nav.drop_key;
            let live = ui.drop_live();
            super::hud::show_drop_elements(&mut ui.values, drop, x.event.setup.free_ride, live);
            // then the camera's types: the profile's saved one for its fallback, the splits callout off with the
            // reverse camera
            if let Some(fe) = ui.fe.as_mut() {
                super::fe::flow::race_start_camera(fe, &mut ui.values);
            }
        }
        self.messages(ui, s, x, world);
        if let Some((k, _ms)) = e.and_then(|e| e.event.split) {
            match split_callout_kind(x.event.setup.event_type, k, global_event(ui)) {
                SplitCallout::Race => self.split_callout(ui, s, x, world),
                SplitCallout::Survive => self.survive_callout(ui, s, x),
                SplitCallout::None => {}
            }
        }
        // the score manager's writes of the HUD message for the rewind hint (`ScoreManager_OnMsgRiderDead` 0x824C2A40,
        // the update's rewind watch 0x824C5998, 0x824C27F0 and a failed end 0x824CE208)
        if let Some(e) = e {
            rewind_hint_values(&mut ui.values, &mut ui.loc, e.event.hint);
        }
        self.score_manager_feed(ui, s, x);
        self.project(ui, s, x);
        // the score manager posts the results after the frame modules' update (`ScoreManager_Update` last in 0x823D18B8)
        if e.is_some_and(|e| e.event.results) {
            // the handlers stop the profile's stopwatch before they clear +0xF53 (0x82399CA8, 0x82396098)
            if let Some(fe) = ui.fe.as_mut() {
                fe.playtime.race_end(super::fe::playtime::time_base());
            }
            self.race_started = false;
        }
        // 0x824833E8: the live Explore leaderboard of a trick-ghost or survive drop (the game modes' vt+0x48, vtables
        // up to 0x8202CF80, from `FMMetaManager_Update` 0x823995A8…0x823995B8 with +0xF53: set by `MsgTriggerRaceStart`
        // 0x82399E40, cleared at the results); not the Global Events' (game mode 3): their vtable's slot +0x48 is the
        // live event manager's 0x8242C148 (vtable 0x8201E838; 3.02's TU2 0x82401A18, vtable TU2 0x8201E1E0, whose
        // board is TU2 0x8244C208 → 0x8244B8F0 in the vtables TU2 0x82024200 / 0x82027520 / 0x8202CDE8)
        let started = matches!(
            x.event.state,
            EventState::Running
                | EventState::DelayedFinish
                | EventState::Finished
                | EventState::LoopOutro
                | EventState::LoopRestart
        );
        if started && !global_event(ui) {
            let et = x.event.setup.event_type;
            if let Some(t @ (EventType::TrickGhosts | EventType::SurviveToDeath)) = et {
                let value = if t == EventType::TrickGhosts {
                    s.score.score
                } else {
                    ui.values.float(id::PLAYER_DESCENT_WITH_LAPS) * 1000.0
                };
                let player = self.player_name(ui);
                // 0x82482E88: 0x823BD358 of UI 0x229 and 0 (the own best's, 0x82487E00, the same)
                let picture = Self::own_picture(&ui.values);
                // the game mode's list as it stands (0x82482AF0 reads +0x8F18 at every update): the post-race menu's
                // drop selection builds it again, so a restart after a new best rides against the new best
                let list = ui.fe.as_ref().map(|f| &f.explore_list);
                let own_best = list.and_then(|l| l.own_best(ui.nav.drop_key));
                let friend = list.and_then(|l| l.friend(ui.nav.drop_key)).cloned();
                let frame = super::leaderboard::ExploreFrame {
                    event_type: t,
                    player: &player,
                    picture: &picture,
                    value,
                    own_best,
                    friend: friend.as_ref(),
                };
                self.explore.update(&mut ui.values, &mut ui.loc, frame);
            }
        }
        // 0x824CDA28 (every update in state 1 or 3; `[0x837EC990]` = −1.0): races against rivals (types 6 / 7) → the
        // race leaderboard 0x824CC8B8; type 1 (trick bots) → the standings 0x824CD2A0 (`hud.md` §5.9); not in game mode
        // 3 (0x824CDA64…0x824CDA70). 3.02's TU2 0x82497BC0: in game mode 3 the race leaderboard (TU2 0x82496958) of a
        // head-to-head event's race alone (TU2 0x82497C44…0x82497C8C: 0x825403A8 → 0x82541EC8, then types 7 / 6).
        let lb = matches!(x.event.state, EventState::Running | EventState::Finished) && !x.event.waiting;
        let head_to_head = ui.head_to_head_event();
        let board = tick_board(x.event.setup.event_type, global_event(ui), head_to_head);
        // a network session's round: the player and the round's riders in the slots (every event type of the mode)
        if let Some(hud) = self.session.as_ref() {
            if lb && let Some(t) = x.event.setup.event_type {
                let entrants = self.session_entrants(ui, s, x, hud);
                let course = x.event.setup.course.map(|c| (c.start_y, c.end_y));
                super::session_board::update(&mut ui.values, &mut ui.loc, t, hud, &entrants, course);
            }
        } else if lb && board == TickBoard::TrickStandings {
            self.trick_standings(ui, s, x, world);
        }
        self.pool_names(ui, x);
        if lb
            && board == TickBoard::Race
            && self.session.is_none()
            && let Some(t @ (EventType::RaceGhosts | EventType::RaceBots)) = x.event.setup.event_type
            && let Some(c) = x.event.setup.course
        {
            // the player's row: the gamertag and the gamer picture (0x824CCAB8: 0x823BD358 of UI 0x229 and 0)
            let player = RaceEntrant {
                name: self.player_name(ui),
                picture: Self::own_picture(&ui.values),
                active: true,
                finish_ms: x.event.finish_ms,
                y: Some(s.position.y),
            };
            let racers = self.racers(ui, x, world);
            race_update(&mut ui.values, &mut ui.loc, t, &player, &racers, (c.start_y, c.end_y), head_to_head);
        }
        // `ScoreManager_FinishTrack` 0x824CBC08: the finish message (UI 0xF2 / 0xF3, 0x14B off)
        if x.event.finish_message.is_some() && !self.finish_posted {
            let key = if x.event.setup.event_type == Some(EventType::SurviveToDeath) {
                "TXT_HUDMESSAGE_SURVIVED"
            } else {
                "TXT_HUDMESSAGE_FINISHED"
            };
            let text = ui.loc.text(key);
            ui.values.set_str(id::FINISH_MESSAGE, text);
            ui.values.set_bool(id::FINISH_MESSAGE_ACTIVE, true);
            ui.values.set_bool(id::WINGSUIT_ACTIVE, false);
            self.finish_posted = true;
        }
        // `ScoreManager_UpdateAfterFinish` (0x824CBDB0), a survive loop's state 3 → 4: 0xE498270E {0}, the HUD hidden
        // (0x8238C100 → 0x82385110) until the next race start
        if x.event.state == EventState::LoopOutro && self.event_state != EventState::LoopOutro {
            let mode = ui.fe.as_ref().map(|f| f.game_mode);
            let live = ui.drop_live();
            let free_ride = x.event.setup.free_ride;
            super::hud::set_hud_shown(&mut ui.values, false, false, ui.nav.drop_key, free_ride, live, mode);
        }
        self.event_state = x.event.state;
        // `ScoreManager_Update`'s last write (0x824CEB28…0x824CEB50): `NIS_IsActive` (UI 0x1B7) = the player's
        // `BLN_NisActive` (entity bool 0x83) — what the HUD's show reads (`hud::set_hud_shown`).
        ui.values.set_bool(id::NIS_IS_ACTIVE, nis_is_active(s, x));
    }

    /// The player's leaderboard name: the gamertag (0x823BD290, `USER_gamertag` UI 0x22B); the rider's name without a
    /// signed-in front end (the HUD tools).
    fn player_name(&self, ui: &GameUi) -> String {
        match ui.values.str(USER_GAMERTAG) {
            "" => self.rider.clone(),
            t => t.to_string(),
        }
    }

    /// 0x824CD2A0 (`TrickStandings::update`): the player (score value 0xC2, gamertag, picture) and the session's bots
    /// ([`trick_bots`]) against the player's course progress (0x824CC250, `EventManager::progress`; `hud.md` §5.9).
    fn trick_standings(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session, world: &World) {
        // the picture: 0x824CD424, 0x823BD358 of UI 0x229 and 0
        let player = RaceEntrant {
            name: self.player_name(ui),
            picture: Self::own_picture(&ui.values),
            active: true,
            ..Default::default()
        };
        let drop = ui.nav.drop_key;
        let world_tour = ui
            .fe
            .as_ref()
            .and_then(|f| f.career.event(drop))
            .is_none_or(|e| e.drop_type == ssx_assets::career::DropType::Campaign);
        let racers = self.racers(ui, x, world);
        let bots = x.bots.as_ref().map_or_else(Vec::new, |b| trick_bots(b, racers, &x.event.racers));
        let progress = x.event.progress;
        let frame = crate::game::leaderboard::TrickFrame {
            event_type: EventType::TrickBots,
            player: &player,
            points: s.score.score,
            progress,
            world_tour,
            bots: &bots,
        };
        self.trick.update(&mut ui.values, &mut ui.loc, frame);
    }

    /// A round's board entrants: the player (its gamertag and picture, its own finish clock, points and descent) and
    /// the riders of the score manager's live racer slots in their order (their drawn heights; their names, finishes,
    /// points and descents the server's), each with its place among every rider as the host ranked them.
    fn session_entrants(
        &self,
        ui: &GameUi,
        s: &RiderState,
        x: &Session,
        hud: &super::session_board::SessionHud,
    ) -> Vec<super::session_board::Entrant> {
        // the player's picture as the race leaderboard's own row has it ([`Self::own_picture`])
        let mut out = vec![super::session_board::Entrant {
            name: self.player_name(ui),
            picture: Self::own_picture(&ui.values),
            player: true,
            finish_ms: x.event.finish_ms,
            out: x.event.result.as_ref().is_some_and(|r| r.failed),
            y: s.position.y,
            points: s.score.score.max(0.0) as u32,
            descent_mm: x.event.descent_mm(s.score.descent),
            place: hud.player_place,
        }];
        let Some(b) = x.bots.as_ref() else { return out };
        for (_, id) in b.live_slots.occupants() {
            let (Some(racer), Some(r)) = (b.live.iter().find(|r| r.id == id), hud.riders.get(&id)) else { continue };
            out.push(super::session_board::Entrant {
                name: r.name.clone(),
                picture: r.picture.clone(),
                player: false,
                finish_ms: r.finish_ms,
                out: r.out,
                y: racer.position.y,
                points: r.points,
                descent_mm: r.descent_mm,
                place: r.place,
            });
        }
        out
    }

    /// The player's own gamer picture on the HUD's boards: 0x823BD358 of the controller (`USER_controllerid` UI 0x229)
    /// and the size 0 (`img://gamerpic://%u_%s_%u@local.dds` of the gamertag 0x823BD290 reads, `USER_gamertag` UI
    /// 0x22B) — the Explore leaderboard's player and own best (0x82482E88, 0x82487E00), the race leaderboard's player
    /// (0x824CCAB8) and own racer (0x824CB78C), the trick standings' player (0x824CD424).
    fn own_picture(values: &UiValues) -> String {
        let controller = i64::from(values.int(crate::game::fe::pads::USER_CONTROLLER_ID));
        super::gamerpic::local(controller, values.str(USER_GAMERTAG), super::gamerpic::SMALL)
    }

    /// The race leaderboard's picture of a player's racer (kind 2, 0x824CB724…0x824CB7B0): the player's own gamer
    /// picture ([`Self::own_picture`], 0x824CB784…0x824CB78C) when the drop screen's rival panel (UI 0x90) +0x281 says
    /// its target is the player's best, else `img://gamerpic://%u_%s_%u.dds` (0x8202E72C) of the controller
    /// (`USER_controllerid` UI 0x229), the racer's name and 0 (0x824CB7A0).
    fn player_racer_picture(values: &UiValues, name: &str) -> String {
        if values.rival(crate::game::fe::globe::RIVAL_PANEL).is_some_and(|p| p.personal_best) {
            Self::own_picture(values)
        } else {
            let controller = i64::from(values.int(crate::game::fe::pads::USER_CONTROLLER_ID));
            super::gamerpic::plain(controller, name, super::gamerpic::SMALL)
        }
    }

    /// The score manager's racers for the race leaderboard by their identity kind (0x824CB548): the session's bots and
    /// explore racers (kind 1: the character's name and icon), the player's own ghost and a friend's (kind 2,
    /// 0x824CB6E0…: the entity's name — its request's, `TXT_PERSONAL_BEST` or the friend's — and a gamer picture),
    /// then in 3.02's head-to-head event the notified players' entities (kind 3, the same branch: the name the last
    /// record's bind gave the entity, [`Self::pool_names`], and a gamer picture; present by the entity's +0x454,
    /// `ssx_physics::session::bots::rivals`); else the driver's ghosts.
    fn racers(&self, ui: &mut GameUi, x: &Session, world: &World) -> Vec<RaceEntrant> {
        let Some(b) = x.bots.as_ref() else { return self.ghost_racers.clone() };
        let inputs = b.racers(world);
        let mut out: Vec<RaceEntrant> = b
            .bots
            .iter()
            .enumerate()
            .map(|(k, bot)| {
                let (name, picture) = if bot.request.identity_kind() == 1 {
                    let key = self.rider_titles.get(&bot.request.character).cloned().unwrap_or_default();
                    let name = ui.loc.text(&key);
                    let picture = character_picture(&name);
                    (name, picture)
                } else {
                    let name = match &bot.request.name {
                        ssx_physics::session::bots::RacerName::Text(key) => ui.loc.text(key),
                        ssx_physics::session::bots::RacerName::Character => {
                            ui.loc.text(self.rider_titles.get(&bot.request.character).map_or("", String::as_str))
                        }
                        ssx_physics::session::bots::RacerName::Player(name) => name.clone(),
                    };
                    let picture = Self::player_racer_picture(&ui.values, &name);
                    (name, picture)
                };
                RaceEntrant {
                    picture,
                    name,
                    // the race leaderboard's test (0x824CC8B8 → the racer's 0xD6FEE28B vt+0x28 = entity +0x454):
                    // record flag 0x20 as the racers manager last copied it (0x824FDE78; `bots.md` §16)
                    active: bot.present,
                    finish_ms: x.event.racers.get(k).and_then(|r| r.finish_ms),
                    y: inputs.get(k).copied().flatten().map_or(Some(bot.position.y), |r| r.y),
                }
            })
            .collect();
        out.extend(self.streamed_entrants(&ui.values, b, &inputs, &x.event.racers));
        out
    }

    /// The notified players' entities among the score manager's rivals as the race leaderboard reads them (kind 3,
    /// 0x824CB6E0…): the entity's name ([`Self::pool_names`]) and a gamer picture of it, present by its +0x454, its
    /// race interface's finish (`progress`) and its height (`inputs`), in the slots
    /// [`ssx_physics::session::bots::BotRace::streamed_rival_slots`] names.
    fn streamed_entrants(
        &self,
        values: &UiValues,
        b: &ssx_physics::session::bots::BotRace,
        inputs: &[Option<ssx_physics::event::RacerInput>],
        progress: &[ssx_physics::event::RacerProgress],
    ) -> Vec<RaceEntrant> {
        (b.streamed_rival_slots())
            .map(|(k, entry)| {
                let name = self.pool_names.get(entry).cloned().flatten().unwrap_or_default();
                RaceEntrant {
                    picture: Self::player_racer_picture(values, &name),
                    name,
                    active: b.spawner.as_ref().is_some_and(|sp| sp.present(entry)),
                    finish_ms: progress.get(k).and_then(|r| r.finish_ms),
                    y: inputs.get(k).copied().flatten().and_then(|r| r.y),
                }
            })
            .collect()
    }

    /// The names the racers' pool entities carry: a bind of a notified player's record hands the record's name
    /// (+0x17F4, the `BIGD` block's as 0x82539528 copied it) to the entity's name service (0x82501670…0x82501688: the
    /// +0x14 interface's vt+0x10), which the race leaderboard's names read (0x824CB548: kinds 2 and 3, its vt+0x14 at
    /// 0x824CB6E0…0x824CB6F0); the entity keeps it after the release.
    fn pool_names(&mut self, ui: &GameUi, x: &Session) {
        use ssx_physics::session::bots::spawner::Holder;
        let Some(sp) = x.bots.as_ref().and_then(|b| b.spawner.as_ref()) else { return };
        let owner = &ui.live_events.bigworld.owner;
        for (holder, entry) in sp.bound() {
            let Holder::Record(key) = holder else { continue };
            if let (Some(r), Some(name)) = (owner.record(key), self.pool_names.get_mut(entry)) {
                *name = Some(String::from_utf8_lossy(&r.name).into_owned());
            }
        }
    }

    /// The score manager's `ScoreManager_FeedHud` (0x824C8DB0) calls since the last copy (`ssx_physics::event::HudFeedCalls`):
    /// the trick record and the combo list a reset cleared (+0x280 = −1, +0x274 = +0x270; a loop restart the record
    /// only), then the copy in the state the last call read. A level's start (the Init's reset) and a restart
    /// ([`ssx_physics::event::EventManager::reset`]) copy before the level's first update; a step, the race start's
    /// reset or loop restart and a paused frame of states 2–4 copy after it.
    pub fn score_manager_feed(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session) {
        // the score manager's run value in the state this copy reads (0x824C2848 reads it live when the HUD's post
        // reaches the live events' handler, after the step and its copy: nothing moves it in between), by the UI drop's
        // type (0x82EABDA0), `FLT_Points`, `FLT_Descent` and the rider's height (`EventInputs::player_y`'s source)
        ui.run_value = x.event.run_value(ui.event_type, s.score.score, s.score.descent, s.traj.y);
        let calls = x.event.hud_feed;
        let last = self.fed.replace(calls);
        if last == Some(calls) {
            return;
        }
        if last.map(|l| l.resets) != Some(calls.resets) {
            self.combo.clear();
            self.record = TrickRecord::default();
        }
        if last.map(|l| l.loop_restarts) != Some(calls.loop_restarts) {
            self.record = TrickRecord::default();
        }
        if last.map(|l| l.feeds) != Some(calls.feeds) {
            self.feed_hud(ui, s, x, calls.state);
        }
    }

    /// `ScoreManager_FeedHud` 0x824C8DB0 with the score manager in `state` (+0x1D4).
    fn feed_hud(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session, state: EventState) {
        let sc = &s.score;
        let rider = self.rider.clone();
        let name = match self.record.kind {
            RecordKind::None | RecordKind::Rewind => String::new(),
            _ => trick_name(&mut ui.loc, &record_view(&self.record), &rider, false),
        };
        // 3.02's FeedHud (TU2 0x82492D28): `HUD_RaceTime` is the heat's clock in a head-to-head event
        let race_clock = if ui.head_to_head_event() { &x.event.heat_clock } else { &x.event.clock };
        let v = &mut ui.values;
        v.set_int(id::RACE_TIME, race_clock.ms() as i32);
        v.set_float(id::PLAYER_SPEED, s.player_speed);
        v.set_float(id::PLAYER_DESCENT_WITH_LAPS, x.event.descent_mm(sc.descent) as f32 * 0.001);
        v.set_float(id::PLAYER_DESCENT, ((sc.descent * 1000.0) as i64 as f32) * 0.001);
        v.set_float(id::SCORE, sc.score);
        // `FLT_BoostPercent` as the scoring op stored it (0x82CED804…0x82CED80C, `FLT_Boost / MaxBoost`): held through
        // the executions that skip the award (a NIS, 0x82CF1D44) and the paused frames, a rewind snapshot's on a restore
        v.set_float(id::BOOST_PERCENT, sc.boost_percent);
        v.set_bool(id::IS_BOOSTING, s.boost.is_boosting);
        v.set_bool(id::IS_REWINDING, sc.is_rewinding_backwards);
        let count = x.manager.count;
        v.set_int(id::REWIND_COUNT, count.rewinds_left);
        v.set_int(id::REWIND_COUNT_INITIAL, count.initial);
        v.set_bool(id::REWIND_COUNT_INFINITE, count.infinite);
        v.set_bool(id::REWIND_COUNT_ENABLED, count.enabled);
        v.set_float(id::REWIND_SCORE, if sc.is_rewinding_backwards { sc.rewind_bank } else { 0.0 });
        v.set_int(id::FLOW_LEVEL, sc.flow_level);
        v.set_bool(id::IS_AWESOME, sc.is_awesome);
        let timer = if sc.is_super_awesome { sc.super_timer } else { sc.awesome_timer };
        v.set_int(id::AWESOME_WARN_TIER, i32::from(timer > 0.0 && timer <= self.tricky_warn));
        v.set_bool(id::IS_SUPER_AWESOME, sc.is_super_awesome);
        v.set_float(id::SUPER_AWESOME_ACTIVATION_PERCENTAGE, sc.super_activation);
        v.set_float(id::TRICK_AIR_DIST, sc.flight_distance);
        v.set_int(id::TRICK_TIER, i32::from(self.record.tier));
        v.set_bool(id::TRICK_IS_DUPLICATE, self.record.duplicate);
        v.set_str(id::TRICK_GRAB_NAME, name);
        v.set_float(id::COMBO_CURRENT_TIMER_PERCENTAGE, sc.combo_pct);
        v.set_float(id::WINGSUIT_USAGE, s.wingsuit.use_percentage);
        // `BLN_State_Wingsuit` (0x8D) in state 1 (0x824C9090…)
        v.set_bool(id::WINGSUIT_ACTIVE, s.wingsuit.signal && state == EventState::Running);
        let h = s.survival.hud();
        v.set_float(id::ARMOUR, h.armour);
        v.set_float(id::HEAD_LAMP_LEVEL, h.head_lamp_battery);
        v.set_float(id::PULSE_GOGGLE_LEVEL, h.pulse_goggles_battery);
        v.set_float(id::HEALTH, h.health);
        v.set_float(id::HEALTH_MAX, h.health_max);
        v.set_float(id::TEMPERATURE, h.temperature);
        v.set_float(id::TEMPERATURE_MAX, h.temperature_max);
        v.set_float(id::ICE_AXE_EFFECTIVENESS, h.ice_axe_effectiveness);
        v.set_float(id::WINGSUIT_EFFECTIVENESS, s.wingsuit.effectiveness);
        v.set_float(id::OXYGEN_TANK_LEVEL, h.oxygen_tank);
        v.set_bool(id::IS_OXYGEN_USE_REQUESTED, h.oxygen_use_requested);
    }

    /// The frame modules' projections, once per game frame, a paused one included (`FSGameSimulationBE_Step`
    /// 0x823D2DF0 runs them outside what the pause holds): `GhostManager_Update` 0x824B61B0 → 0x8253C7C8 (at
    /// 0x823D314C) the ghosts' names while its +0x1E8 holds ([`Self::ghosts`]), then 0x823834C0 → 0x82450BD0 (in
    /// 0x823D18B8) with the race latch +0xF53 the wingsuit timer beside the rider in the air (0x8244F0C0) and the
    /// tombstones (0x824509A0; without the latch an empty list). Each written list is marked changed (0x8256C980), so
    /// its billboards redraw with the frame's `HUD_RaceStarted` (0x8262FEE8): the HUD's hide reaches them in a pause.
    /// A ghost list not written (from the results on) keeps its billboards as last drawn.
    pub fn project(&self, ui: &mut GameUi, s: &RiderState, x: &Session) {
        let in_air = s.bln_in_air().then_some([s.position.x, s.position.y, s.position.z]);
        self.project_into(&mut ui.values, &mut ui.loc, in_air, x.tombstones.as_ref());
    }

    /// [`Self::project`] with the rider's position when in the air (the entity's bool 0x6C) and the session's
    /// tombstones.
    fn project_into(
        &self,
        v: &mut UiValues,
        loc: &mut Localization,
        in_air: Option<[f32; 3]>,
        tombstones: Option<&Tombstones>,
    ) {
        let latch = self.race_started;
        let tombstones = if latch { tombstone_points(tombstones, loc) } else { Vec::new() };
        if let Some(cam) = &self.camera {
            if let Some(ghosts) = &self.ghosts {
                v.set(id::GHOST_LIST, UiValue::Markers(ghost_list(cam, ghosts)));
            }
            // the rider's screen point 75 px right of it
            if let Some(p) = in_air.filter(|_| latch) {
                let [x, y] = wingsuit_timer_pos(cam, p);
                v.set_float(id::WINGSUIT_TIMER_POS_X, x);
                v.set_float(id::WINGSUIT_TIMER_POS_Y, y);
            }
            v.set(id::TOMBSTONE_LIST, UiValue::Markers(tombstone_list(cam, &tombstones)));
        } else if latch {
            // PORT(choice): without a camera (the headless tools) the wingsuit timer sits at the stage centre (640,
            // 541); the viewer passes its camera (`HudFeed::camera`), and the game always has one.
            v.set_float(id::WINGSUIT_TIMER_POS_X, 640.0);
            v.set_float(id::WINGSUIT_TIMER_POS_Y, 541.0);
        }
    }

    /// A paused frame's HUD side (0x823D2DF0 while the pause holds the simulation): the frame modules' projections
    /// ([`Self::project`]), then `ScoreManager_Update` 0x824CE910's copy into the HUD — `ScoreManager_FeedHud` in states
    /// 2, 3 and 4 (in state 1 it waits for the pause's end, +0x1DC) — and its last write, `NIS_IsActive` (UI 0x1B7);
    /// the scoring messages come only with a step.
    pub fn paused_frame(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session) {
        self.project(ui, s, x);
        self.score_manager_feed(ui, s, x);
        ui.values.set_bool(id::NIS_IS_ACTIVE, nis_is_active(s, x));
    }

    /// The frame modules' part of a frame whose simulation step writes into held copies of the table (a network
    /// session's pause, `shell::game_level`): the projections and `NIS_IsActive` on the shown table.
    pub fn frame_modules(&self, ui: &mut GameUi, s: &RiderState, x: &Session) {
        self.project(ui, s, x);
        ui.values.set_bool(id::NIS_IS_ACTIVE, nis_is_active(s, x));
    }

    /// The scoring scene op's messages of this step to their two listeners: the score manager (`MsgScoreTrickUpdate`
    /// 0x824C1810, `MsgScoreBanksFlushed` 0x824CA078, `MsgScoreComboEnded` 0x824CD8E8 — each rewriting the trick list
    /// 0x824C98B8) and the HUD's bridge (0x82407838 / 0x82407900 → 0x82407468 → the data events 0x8263B930). The op
    /// posts them into the module's list (0x82AB7AA0) in its order (`EvaluateAndAward` 0x82CF1818: the trick update,
    /// the flushes, the combo's end); the module's post-step 0x82AB7F10, in the physics manager's step, dispatches them
    /// in that order before the FE update (0x823D1A88) and `ScoreManager_Update` (0x823D1AD0): after the step, before
    /// this step's [`Self::score_manager_feed`].
    fn messages(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session, world: &World) {
        let sc = &s.score;
        let rider = self.rider.clone();
        let mut list_changed = false;
        if let Some(r) = sc.trick_update {
            self.record = r;
        }
        for f in sc.flushed.iter().flatten() {
            if f.is_bad_landing {
                self.combo.clear();
            } else if self.record.kind != RecordKind::None {
                self.combo.push(self.record);
            }
            self.record = TrickRecord::default();
            ui.values.set_int(id::COMBO_LEVEL, sc.combo_count as i32);
            ui.values.set_float(id::COMBO_TRICK_POINTS, sc.combo_points);
            ui.values.set_float(id::COMBO_TOTAL_POINTS, sc.combo_points);
            list_changed = true;
            // the HUD's handler reads UI 0x146 at the dispatch: the last feed's, before this step's
            let duplicate = ui.values.bool(id::TRICK_IS_DUPLICATE);
            ui.hud.messages.push(HudMessage::BanksFlushed { captured: f.is_points_captured, duplicate });
        }
        if let Some(m) = sc.combo_ended {
            ui.values.set_float(id::COMBO_BONUS_POINTS, m.bonus_points);
            ui.values.set_float(id::COMBO_TRICK_POINTS, m.trick_points);
            ui.values.set_float(id::COMBO_TOTAL_POINTS, m.total_points);
            ui.values.set_int(id::COMBO_LEVEL, 0);
            ui.values.set_bool(id::COMBO_SUCCESS, m.success);
            self.combo.clear();
            self.record = TrickRecord::default();
            list_changed = true;
            // … and for a drop of event type 1 the standings (0x824CD2A0), whatever the event's state.
            if x.event.setup.event_type == Some(EventType::TrickBots) {
                self.trick_standings(ui, s, x, world);
            }
            ui.hud.messages.push(HudMessage::ScoreComboEnded(ComboEnded {
                success: m.success,
                trick_points: m.trick_points,
                bonus_points: m.bonus_points,
                total_points: m.total_points,
                combo_level: m.combo_level,
            }));
        }
        if list_changed {
            let names: Vec<String> =
                self.combo.iter().map(|r| trick_name(&mut ui.loc, &record_view(r), &rider, true)).collect();
            ui.values.set(id::COMBO_TRICK_LIST, UiValue::List(names));
        }
    }

    /// `FUN_82387670` at the drop's load (message 0x679CD6E4, posted by the level's start): the drop's first start /
    /// end locator heights into UI 0x138 / 0xED, zeros when the drop's heights are not found. The game writes them at
    /// every level's load; the port writes them on the level's first feed, because one value table outlives the levels
    /// of a session and a `written` test on it would keep the first level's course for all the others.
    fn write_course_heights(&mut self, ui: &mut GameUi, course: Option<Course>) {
        self.heights.write(&mut ui.values, course);
    }

    /// 0x824CB7C0 (a race's split, index ≥ 1; not in game mode 3): the racer with the lowest height against the
    /// player's, the gap as a time (`clock / (start − y_low) · (y_me − y_low)` behind, mirrored ahead) in
    /// `TXT_SPLITS_YOU_ARE_BEHIND` / `…_AHEAD` (0x82436A60, 0x824CB548); the callout struct 0x12D (0x82485F40) and
    /// `HUD_SPLITS_SplitsCalloutEnabled`. Racers with an entity only: a map's gamemode's targets have no height to
    /// measure a gap from (gamemodes, M8c).
    fn split_callout(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session, world: &World) {
        let Some(course) = x.event.setup.course else { return };
        let racers = self.racers(ui, x, world);
        let Some((low, y)) =
            racers.iter().filter_map(|r| r.y.map(|y| (r, y))).fold(None::<(&RaceEntrant, f32)>, |a, (r, y)| match a {
                Some((b, by)) if by <= y => Some((b, by)),
                _ => Some((r, y)),
            })
        else {
            return;
        };
        let (ahead, gap) = ssx_physics::event::split_gap(x.event.clock.ms() as f32, course.start_y, s.position.y, y);
        let kind = x.event.setup.event_type.map_or(2, super::leaderboard::value_kind);
        let gap = super::leaderboard::value_text(&mut ui.loc, kind, split_gap_word(gap), true);
        let key = if ahead { "TXT_SPLITS_YOU_ARE_AHEAD" } else { "TXT_SPLITS_YOU_ARE_BEHIND" };
        let body = ui.loc.format(key, &[&gap, &low.name]);
        let callout = SplitsCallout { ahead, show_time: false, kind: 2, body, ..Default::default() };
        ui.values.set(id::SPLITS_CALLOUT, UiValue::Splits(callout));
        ui.values.set_bool(id::SPLITS_CALLOUT_ENABLED, true);
    }

    /// 0x824C2CC0 (a survive drop's split): the player's height above the end locator as a long distance
    /// (`TXT_SPLITS_DISTANCE_REMAINING`, "%1s remaining") while it is above it — no racer's name, `ahead` set,
    /// kind 2; the callout struct 0x12D and `HUD_SPLITS_SplitsCalloutEnabled`.
    fn survive_callout(&mut self, ui: &mut GameUi, s: &RiderState, x: &Session) {
        let Some(course) = x.event.setup.course else { return };
        let Some(left) = survive_left(s.position.y, course.end_y) else { return };
        let text = ui.loc.distance_long(left, 0);
        let body = ui.loc.format("TXT_SPLITS_DISTANCE_REMAINING", &[&text]);
        let callout = SplitsCallout { ahead: true, show_time: false, kind: 2, body, ..Default::default() };
        ui.values.set(id::SPLITS_CALLOUT, UiValue::Splits(callout));
        ui.values.set_bool(id::SPLITS_CALLOUT_ENABLED, true);
    }
}

/// The flow's game mode is 3, the Global Events (0x825775A8 → 0x825775C0; 3.02's TU2 0x825403A8 → 0x825403C0).
fn global_event(ui: &GameUi) -> bool {
    ui.fe.as_ref().is_some_and(|f| f.game_mode == 3)
}

/// What the score manager reads of the flow in each update, handed to the session's event before the frame's steps:
/// game mode 3 ([`ssx_physics::event::EventSetup::global_event`]) and 3.02's `IsHeadToHeadEvent`
/// ([`ssx_physics::event::EventSetup::head_to_head`], [`GameUi::head_to_head_event`]).
pub fn score_manager_flow(ui: &GameUi, setup: &mut ssx_physics::event::EventSetup) {
    setup.global_event = global_event(ui);
    setup.head_to_head = ui.head_to_head_event();
}

/// The course heights' latch (`FUN_82387670`, the handler of message 0x679CD6E4 at the drop's load): UI 0x138 / 0xED
/// once per level. The game writes them at every level's load; one value table outlives the levels of a session, so a
/// `written` test on the table would keep the first level's course for all the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CourseHeights {
    written: bool,
}

impl CourseHeights {
    /// Whether this level's heights are due (and now written): the course's first start / end locator heights, or
    /// zeros when the drop has none (as the game's failed lookup writes).
    fn write(&mut self, v: &mut UiValues, course: Option<Course>) -> bool {
        if self.written {
            return false;
        }
        self.written = true;
        let (start, end) = course.map_or((0.0, 0.0), |c| (c.start_y, c.end_y));
        v.set_float(id::START_ELEVATION, start);
        v.set_float(id::END_ELEVATION, end);
        true
    }
}

/// The board the score manager's tick writes (0x824CDA28): the trick standings 0x824CD2A0 for type 1, the race
/// leaderboard 0x824CC8B8 for the types 7 / 6, none in game mode 3 (`global`, 0x824CDA64…0x824CDA70). 3.02's tick
/// (TU2 0x82497BC0) takes the disc's outside game mode 3 (TU2 0x82497C18…0x82497C40, 0x82497C68…0x82497C8C); in game
/// mode 3 the race leaderboard (TU2 0x82496958) of the types 7 / 6 in a head-to-head event alone (`head_to_head`,
/// TU2 0x82497C44…0x82497C64), nothing otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TickBoard {
    None,
    TrickStandings,
    Race,
}

fn tick_board(event_type: Option<EventType>, global: bool, head_to_head: bool) -> TickBoard {
    match event_type {
        _ if global && !head_to_head => TickBoard::None,
        Some(EventType::TrickBots) if !global => TickBoard::TrickStandings,
        Some(EventType::RaceGhosts | EventType::RaceBots) => TickBoard::Race,
        _ => TickBoard::None,
    }
}

/// What a new split calls out (`0x824CC118`, from `ScoreManager_UpdateRaceProgressAndFinish` 0x824CC250 on a split
/// index that rose): a race's gap to its lowest racer (`0x824CB7C0`, split index ≥ 1 only; nothing in game mode 3,
/// `global`: 0x824CB7E0…0x824CB7EC, 3.02's TU2 0x824957A0…0x824957AC) or a survive drop's height above the end
/// (`0x824C2CC0`, no game-mode test); the trick and free-ride types call nothing out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitCallout {
    None,
    Race,
    Survive,
}

/// The score manager's writes of the HUD message for the rewind hint in their order (`ssx_physics::death::HintWrites`):
/// `ScoreManager_ShowRewindDeathHint` 0x824C26F8 (UI 0xD1 `HUDMESSAGE_IsEnabled` = 1, 0xD4 `HUDMESSAGE_Title` and
/// 0xD3 `HUDMESSAGE_Message` from the text database, 0x8256A878 → 0x823A1958), then the last write of 0xD1.
fn rewind_hint_values(v: &mut UiValues, loc: &mut Localization, w: HintWrites) {
    if w.shown {
        v.set_bool(id::HUDMESSAGE_IS_ENABLED, true);
        v.set_str(id::HUDMESSAGE_TITLE, loc.text("TXT_HUDMESSAGE_REWIND_DEATH_HINT_TITLE"));
        v.set_str(id::HUDMESSAGE_MESSAGE, loc.text("TXT_HUDMESSAGE_REWIND_DEATH_HINT_MSG"));
    }
    if let Some(on) = w.enabled {
        v.set_bool(id::HUDMESSAGE_IS_ENABLED, on);
    }
}

fn split_callout_kind(event_type: Option<EventType>, split: i32, global: bool) -> SplitCallout {
    match event_type {
        Some(EventType::RaceGhosts | EventType::RaceBots) if split >= 1 && !global => SplitCallout::Race,
        Some(EventType::SurviveToBottom | EventType::SurviveToDeath) => SplitCallout::Survive,
        _ => SplitCallout::None,
    }
}

/// The race split's gap as 0x824CB7C0 hands it to the value text (0x82436A60, `r5`): `fctidz` (0x824CB98C ahead,
/// 0x824CBAA0 behind), stored as a doubleword (`stfd` +0x70) and read back as its low word (`lwz` +0x74). A gap at or
/// past 2^63 ms gives −1 (`TXT_N_A`), one of 2^32 … 2^63 ms its low 32 bits, a negative one its two's complement, NaN
/// 0 (`fctidz`'s 0x8000000000000000; Rust's saturating cast gives 0, of the same low word). A racer of a hostile
/// catch-up curve reaches all of them (`Docs/research/bots.md` §2).
fn split_gap_word(gap: f32) -> i32 {
    gap as i64 as i32
}

/// A survive drop's callout value (`0x824C2CC0`): the player's height above the end locator while above it.
fn survive_left(y: f32, end: f32) -> Option<f32> {
    let left = y - end;
    (left > 0.0).then_some(left)
}

/// The drops `DO_NisPrompt` 0x824DD480 never prompts on, besides the tutorial drops: `chapter_11_drop_h2h`
/// ([0x837FBA48], 0x82577D40) and the two tutorials ([0x837FBA60] / [0x837FBA50], 0x82577C78).
const NO_PROMPT_DROPS: [u32; 3] = [0x28F6_34F8, 0xC145_699A, 0xB0F3_51A2];

/// Whether `DO_NisPrompt` 0x824DD480 raises the prompt: not with `HUD_NONISPROMPT` (UI 0x11A: the level came from the
/// front end, `fe::flow::front_end_meta_values`), not on a tutorial drop (0x8258DAC8), not after a survive loop
/// (`[0x837EC5B0]` +0x1D8 ≠ 0), not on [`NO_PROMPT_DROPS`] — and never in a network session's level (`session`).
pub fn nis_prompt_shown(drop: u32, no_prompt: bool, tutorial: bool, loops: u32, session: bool) -> bool {
    // Docs/architecture/multiplayer.md §6.4
    // PORT(choice): the user's, 2026-11-08 (a change of equipment makes no sense in a multiplayer session) — a network
    // session's level counts as HUD_NONISPROMPT (UI 0x11A) raised; the game's own rule (0x11A set when the front end's
    // frame state begins, 0x82381C88) leaves the prompt to a level restarted in place, which a session's next round on
    // the same drop is (A_GameRestartStage); the game has no network sessions.
    !no_prompt && !session && !tutorial && loops == 0 && !NO_PROMPT_DROPS.contains(&drop)
}

/// The ready loop's objectives (`DO_NisPrompt` 0x823EA080 → 0x824DD480, `DO_BoostNotification` 0x823EA718 →
/// 0x824DD6C0, `DO_NisTitle` 0x823EA138 → 0x824DD638) on the level's drop, the profile's tutorial drops and whether
/// the level is a network session's ([`ready_loop_values`]).
fn ready_loop_objectives(ui: &mut GameUi, loops: u32) {
    let drop = ui.nav.drop_key;
    let (tutorial, session) = match ui.fe.as_ref() {
        Some(fe) => (fe.profile.is_tutorial_drop(drop), fe.network_session),
        None => (ssx_assets::career::Profile::new().is_tutorial_drop(drop), false),
    };
    // (a Global Event's watcher has no ride to equip for either)
    let session = session || ui.live_events.watch.on;
    ready_loop_values(&mut ui.values, &mut ui.loc, drop, tutorial, loops, session);
}

/// The ready loop's objectives' writes: the prompt ([`nis_prompt_shown`]), `HUD_NONISPROMPT` cleared, the boost
/// notification except on a tutorial drop (0x8258DAC8), the NIS title cleared.
fn ready_loop_values(v: &mut UiValues, loc: &mut Localization, drop: u32, tutorial: bool, loops: u32, session: bool) {
    if nis_prompt_shown(drop, v.bool(id::NO_NIS_PROMPT), tutorial, loops, session) {
        let text = loc.text("TXT_NISPROMPT_MESSAGE");
        v.set_str(id::NIS_PROMPT_MESSAGE, text);
        v.set_int(id::NIS_PROMPT_CALLOUT, 4);
        v.set_bool(id::NIS_PROMPT_ACTIVE, true);
    }
    v.set_bool(id::NO_NIS_PROMPT, false);
    if !tutorial {
        v.set_bool(id::BOOST_NOTIFICATION_ENABLED, true);
    }
    v.set_str(id::NIS_TITLE_MESSAGE, "");
    for i in [id::NIS_TITLE_ACTIVE, id::NIS_TITLE_ENABLED, id::NIS_TITLE_INITIALIZED] {
        v.set_bool(i, false);
    }
}

/// The trick standings' bots (0x824CD2A0): each session bot under its racer's name and picture, with its live points
/// (`IRaceInterface` +0x60 = +0x50 of the score manager's racer `k`, the replay's `SCOR` as fed: 0x824B5690 → +0x5C)
/// and its recorded score: the flow manager's bot-list entry of its character (0x82577BA8, vector +0x7244), which
/// `GameMode_BuildBotRequests` fills with the drawn row's raw `score` (0x8247ED74 → 0x825790C8: the rivals record's
/// +4, 0x824B66FC) — the request's, as the results read it (`BotRace::scores`), not the replay header's.
fn trick_bots(
    race: &ssx_physics::session::bots::BotRace,
    racers: Vec<RaceEntrant>,
    live: &[ssx_physics::event::RacerProgress],
) -> Vec<TrickBot> {
    race.bots
        .iter()
        .zip(racers)
        .enumerate()
        .map(|(k, (bot, r))| TrickBot {
            name: r.name,
            picture: r.picture,
            live: live.get(k).map_or(0.0, |p| p.points),
            recorded: bot.request.score,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_assets::career::Profile;
    use ssx_assets::career::profile::DropState;
    use ssx_formats::attrib::fnv1;

    /// The rewind hint's writes reach the HUD message: shown with its texts, toggled alone, and nothing written leaves
    /// a tutorial message as it stands.
    #[test]
    fn the_rewind_hint_writes_the_hud_message() {
        let mut loc = Localization::empty(crate::game::loc::Language::English);
        let mut v = UiValues::new();
        v.set_str(id::HUDMESSAGE_TITLE, "tip".to_string());
        rewind_hint_values(&mut v, &mut loc, HintWrites::default());
        assert!(!v.bool(id::HUDMESSAGE_IS_ENABLED) && v.str(id::HUDMESSAGE_TITLE) == "tip");
        rewind_hint_values(&mut v, &mut loc, HintWrites { shown: true, enabled: Some(true) });
        assert!(v.bool(id::HUDMESSAGE_IS_ENABLED));
        assert_eq!(v.str(id::HUDMESSAGE_TITLE), "TXT_HUDMESSAGE_REWIND_DEATH_HINT_TITLE");
        assert_eq!(v.str(id::HUDMESSAGE_MESSAGE), "TXT_HUDMESSAGE_REWIND_DEATH_HINT_MSG");
        rewind_hint_values(&mut v, &mut loc, HintWrites { shown: false, enabled: Some(false) });
        assert!(!v.bool(id::HUDMESSAGE_IS_ENABLED));
        assert_eq!(v.str(id::HUDMESSAGE_TITLE), "TXT_HUDMESSAGE_REWIND_DEATH_HINT_TITLE", "the texts stay");
        // shown, then taken off in the same update: the texts written, the message off
        rewind_hint_values(&mut v, &mut loc, HintWrites { shown: true, enabled: Some(false) });
        assert!(!v.bool(id::HUDMESSAGE_IS_ENABLED));
    }

    /// The tutorial drops are tutorial drops only until the second tutorial is complete (0x8258DAC8); the final drop
    /// and the two tutorials never prompt; a survive loop's later intros do not prompt.
    #[test]
    fn the_ready_loops_prompt_follows_the_profile_and_the_loops() {
        let (prologue, first, second) =
            (fnv1(b"chapter_1_drop_h2h"), fnv1(b"chapter_2_drop_h2h"), fnv1(b"chapter_2_drop_gen_1"));
        let (final_drop, other) = (fnv1(b"chapter_11_drop_h2h"), fnv1(b"exp_alps_vorassay_drop_3"));
        let mut p = Profile::new();
        assert!(p.is_tutorial_drop(prologue) && p.is_tutorial_drop(first) && p.is_tutorial_drop(second));
        assert!(!nis_prompt_shown(prologue, false, p.is_tutorial_drop(prologue), 0, false));
        p.drop_states.insert(second, DropState::Completed);
        // after the second tutorial: the prologue prompts (and has its boost notification), the tutorials do not prompt
        assert!(nis_prompt_shown(prologue, false, p.is_tutorial_drop(prologue), 0, false));
        assert!(!p.is_tutorial_drop(first), "the boost notification shows on a replayed tutorial");
        assert!(!nis_prompt_shown(first, false, p.is_tutorial_drop(first), 0, false));
        assert!(!nis_prompt_shown(second, false, p.is_tutorial_drop(second), 0, false));
        assert!(!nis_prompt_shown(final_drop, false, false, 0, false));
        assert!(nis_prompt_shown(other, false, false, 0, false));
        assert!(!nis_prompt_shown(other, true, false, 0, false), "HUD_NONISPROMPT");
        assert!(!nis_prompt_shown(other, false, false, 1, false), "a survive loop's next intro");
    }

    /// The front end's frame state (0x82381C88) raises `HUD_NONISPROMPT`: the first ready loop after it offers no
    /// "(Y) Change Equipment" and clears it, the ready loop of the level restarted in place offers it; a network
    /// session's level never does — neither after the front end nor on its next round's restart.
    #[test]
    fn the_prompt_comes_on_a_restart_and_never_in_a_session() {
        let drop = fnv1(b"exp_alps_vorassay_drop_3");
        let mut loc = Localization::empty(crate::game::loc::Language::English);
        for session in [false, true] {
            let mut v = UiValues::new();
            let mut hud_ready_seen = true;
            let due = crate::game::fe::flow::front_end_meta_values(&mut v, &mut hud_ready_seen);
            assert!(due && !hud_ready_seen, "0x329E66FA {{1}} after a level came up, once");
            assert!(v.bool(id::NO_NIS_PROMPT) && v.bool(id::NIS_TITLE_ENABLED));
            ready_loop_values(&mut v, &mut loc, drop, false, 0, session);
            assert!(!v.bool(id::NIS_PROMPT_ACTIVE), "the first ready loop after the front end (session {session})");
            assert!(!v.bool(id::NO_NIS_PROMPT), "DO_NisPrompt clears HUD_NONISPROMPT");
            // the restart: the level's objectives run again, the front end not entered
            ready_loop_values(&mut v, &mut loc, drop, false, 0, session);
            assert_eq!(v.bool(id::NIS_PROMPT_ACTIVE), !session, "the restarted level's ready loop (session {session})");
            if !session {
                assert_eq!(v.str(id::NIS_PROMPT_MESSAGE), "TXT_NISPROMPT_MESSAGE");
                assert_eq!(v.int(id::NIS_PROMPT_CALLOUT), 4);
            }
        }
        let mut v = UiValues::new();
        let mut hud_ready_seen = false;
        assert!(!crate::game::fe::flow::front_end_meta_values(&mut v, &mut hud_ready_seen), "the boot's: no level");
    }

    /// `0x824CC118`: only a race's split (index ≥ 1) calls out a gap, a survive drop's any split the height left;
    /// the trick and free-ride types call out nothing (a trick event's popup showed the height ratio as points).
    #[test]
    fn the_split_callout_follows_the_event_type() {
        use SplitCallout::*;
        for (t, split, want) in [
            (Some(EventType::RaceGhosts), 0, None),
            (Some(EventType::RaceGhosts), 1, Race),
            (Some(EventType::RaceGhosts), 8, Race),
            (Some(EventType::RaceBots), 1, Race),
            (Some(EventType::RaceClock), 1, None),
            (Some(EventType::SurviveToBottom), 0, Survive),
            (Some(EventType::SurviveToDeath), 8, Survive),
            (Some(EventType::TrickScore), 1, None),
            (Some(EventType::TrickBots), 1, None),
            (Some(EventType::TrickGhosts), 1, None),
            (Some(EventType::FreeRide), 1, None),
            (Option::<EventType>::None, 1, None),
        ] {
            assert_eq!(split_callout_kind(t, split, false), want, "{t:?} split {split}");
            // game mode 3: 0x824CB7C0 leaves at once, 0x824C2CC0 has no such test
            let global = if want == Race { None } else { want };
            assert_eq!(split_callout_kind(t, split, true), global, "{t:?} split {split} in game mode 3");
        }
    }

    /// The tick's board: the disc's in every game mode but 3 (trick standings for type 1, the race board for 7 / 6),
    /// nothing in game mode 3; 3.02 in game mode 3 the race board of a head-to-head event's race alone.
    #[test]
    fn the_ticks_board_follows_the_game_mode_and_the_head_to_head_event() {
        use TickBoard::*;
        let types = [EventType::TrickBots, EventType::TrickGhosts, EventType::RaceGhosts, EventType::RaceBots];
        let boards = |global, h2h| types.map(|t| tick_board(Some(t), global, h2h));
        assert_eq!(boards(false, false), [TrickStandings, None, Race, Race]);
        assert_eq!(boards(true, false), [None; 4], "0x824CDA64…0x824CDA70");
        assert_eq!(boards(true, true), [None, None, Race, Race], "TU2 0x82497C44…0x82497C8C");
        assert_eq!(tick_board(Some(EventType::RaceClock), true, true), None);
        assert_eq!(tick_board(Option::<EventType>::None, false, false), None);
    }

    /// `0x824C2CC0`: the height above the end while the player is above it.
    #[test]
    fn the_survive_callout_is_the_height_above_the_end() {
        assert_eq!(survive_left(-519.6, -1_280.0), Some(760.4), "760.4 m above the end");
        assert_eq!(survive_left(-1_280.0, -1_280.0), None, "at the end");
        assert_eq!(survive_left(-1_300.0, -1_280.0), None, "below the end");
    }

    /// `0x824CB7C0`: the split's gap word, `fctidz` and the doubleword's low word (0x824CB98C / 0x824CBAA0, `lwz`
    /// +0x74), for every gap a racer can give (a hostile catch-up curve's racer far above or beyond the start).
    #[test]
    fn the_split_gap_word_is_the_low_word_of_fctidz() {
        assert_eq!(split_gap_word(19_150.7), 19_150, "a gap of 19.15 s");
        assert_eq!(split_gap_word(-5.0), -5, "a racer above the start: the negative gap's word");
        assert_eq!(split_gap_word(5.0e9), 705_032_704, "5e9 ms: its low 32 bits");
        assert_eq!(split_gap_word(1.0e30), -1, "past 2^63 ms: TXT_N_A");
        assert_eq!(split_gap_word(f32::INFINITY), -1, "∞: TXT_N_A");
        assert_eq!(split_gap_word(f32::NEG_INFINITY), 0, "−∞: 0x8000000000000000's low word");
        assert_eq!(split_gap_word(f32::NAN), 0, "NaN: 0x8000000000000000's low word");
    }

    /// `FUN_82387670` at every level's load: one value table outlives the levels of a session, so the course heights
    /// are the new level's even when the table already holds another drop's.
    #[test]
    fn a_levels_course_heights_replace_the_previous_levels() {
        let mut v = UiValues::new();
        let mut h = CourseHeights::default();
        assert!(h.write(&mut v, Some(Course { start_y: 1_794.0, end_y: -1_070.0 })));
        assert_eq!((v.float(id::START_ELEVATION), v.float(id::END_ELEVATION)), (1_794.0, -1_070.0));
        assert!(!h.write(&mut v, Some(Course { start_y: 0.0, end_y: -1.0 })), "once per level");
        // the next level's feed
        let mut h = CourseHeights::default();
        assert!(h.write(&mut v, Some(Course { start_y: 308.7, end_y: -1_280.0 })));
        assert_eq!((v.float(id::START_ELEVATION), v.float(id::END_ELEVATION)), (308.7, -1_280.0));
        // a drop without heights writes zeros, as the game's failed lookup does
        let mut h = CourseHeights::default();
        assert!(h.write(&mut v, None));
        assert_eq!((v.float(id::START_ELEVATION), v.float(id::END_ELEVATION)), (0.0, 0.0));
    }

    /// The frame modules' projections are written and marked changed in every frame (a paused one too), so the
    /// billboards redraw with that frame's `HUD_RaceStarted`; without the race latch the tombstones are an empty list
    /// and the wingsuit timer is not placed.
    #[test]
    fn the_projections_are_written_in_every_frame() {
        // (the disc's warning time: 120 ticks)
        let mut f = HudFeed::new("elise", 120.0);
        let identity = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        f.camera = Some(Camera { view_proj: identity, screen: [1280.0, 720.0] });
        f.ghosts = Some(vec![Ghost { id: 7, name: "Gold".into(), colour: 0xFF00_0000, position: [0.0, -0.8, 10.0] }]);
        let mut v = UiValues::new();
        let mut loc = Localization::empty(crate::game::loc::Language::English);
        for _ in 0..2 {
            v.clear_dirty();
            f.project_into(&mut v, &mut loc, Some([0.0, 0.0, 10.0]), None);
            assert!(v.is_dirty(id::GHOST_LIST) && v.is_dirty(id::TOMBSTONE_LIST));
            let g = v.markers(id::GHOST_LIST);
            assert_eq!((g.len(), g[0].x, g[0].y), (1, 640.0, 360.0));
            assert!(v.markers(id::TOMBSTONE_LIST).is_empty());
            assert!(!v.written(id::WINGSUIT_TIMER_POS_X), "no wingsuit timer before the race latch");
        }
        f.race_started = true;
        f.project_into(&mut v, &mut loc, Some([0.0, 0.0, 10.0]), None);
        assert_eq!((v.float(id::WINGSUIT_TIMER_POS_X), v.float(id::WINGSUIT_TIMER_POS_Y)), (715.0, 360.0));
        // `HUD_GhostList` not run (the ghost manager's +0x1E8 clear after the results): the list keeps its last value,
        // unchanged, so its billboards are not drawn again
        f.ghosts = None;
        v.clear_dirty();
        f.project_into(&mut v, &mut loc, Some([0.0, 0.0, 10.0]), None);
        assert!(!v.is_dirty(id::GHOST_LIST) && v.is_dirty(id::TOMBSTONE_LIST));
        assert_eq!(v.markers(id::GHOST_LIST).len(), 1);
    }

    /// The own ghost's leaderboard row: the player's gamer picture (0x823BD358 of UI 0x229 and 0, 0x824CB78C) while
    /// the drop screen's target is the player's best (the offline own row, `drop_panels::write_rival_panel`), else the
    /// controller's gamer picture of the name (0x8202E72C, size 0). Both are the HUD's own form, never UI 0x22C's.
    #[test]
    fn the_own_ghosts_row_shows_the_players_picture() {
        use crate::game::values::{RivalPanel, UiValue};
        let mut v = UiValues::new();
        v.set_str(USER_GAMERTAG, "me");
        v.set_str(crate::game::gamerpic::USER_IMAGEURL, "img://gamerpic://2_me_1@local.dds");
        v.set_int(crate::game::fe::pads::USER_CONTROLLER_ID, 2);
        assert_eq!(HudFeed::player_racer_picture(&v, "Personal Best"), "img://gamerpic://2_Personal Best_0.dds");
        let panel = RivalPanel { personal_best: true, ..Default::default() };
        v.set(crate::game::fe::globe::RIVAL_PANEL, UiValue::Rival(Box::new(panel)));
        assert_eq!(HudFeed::player_racer_picture(&v, "Personal Best"), "img://gamerpic://2_me_0@local.dds");
        assert_eq!(HudFeed::own_picture(&v), "img://gamerpic://2_me_0@local.dds", "the boards' own rows");
    }

    /// 3.02's head-to-head race: the notified players' entities the score manager collected are the race board's
    /// racers — the names their records' binds gave the entities, present by their records' flag 0x20, the finished
    /// one `TXT_HUDMESSAGE_FINISHED` — so the board's rows are written with `HUD_EXPLORE_LeaderboardIsActive` (0xF0 in
    /// 3.02), the 3.02 board's third switch (TU2 0x825F1ED0).
    #[test]
    fn a_head_to_head_races_streamed_rivals_fill_the_race_board() {
        use ssx_physics::Vec3;
        use ssx_physics::event::{EventType, RacerProgress};
        use ssx_physics::session::bots::BotRace;
        use ssx_physics::session::bots::spawner::{
            FLAG_FED, FLAG_GMPY_HELD, FLAG_STREAMED, Holder, NOTIFIED_KIND, NOTIFIED_PRIORITY, NOTIFIED_RACER_TYPE,
            NetRecord, Row, Spawner,
        };
        let (a, b) = (0xA1, 0xB2);
        let record = |key: u32, character: u32| NetRecord {
            key,
            sender: 0x100 + key,
            flags: FLAG_STREAMED | FLAG_FED | FLAG_GMPY_HELD,
            priority: NOTIFIED_PRIORITY,
            racer_type: NOTIFIED_RACER_TYPE,
            kind: NOTIFIED_KIND,
            character,
            position: Vec3::new(0.0, 0.0, 30.0),
            mask: 1,
        };
        let mut sp = Spawner::new();
        sp.game_objects = [(a, 0x1000_00A1), (b, 0x1000_00B2)].into_iter().collect();
        let row = |c: u32, style: u32| Row { style, style_flag: 1, unk_08: 0, character: c };
        sp.install_rows(&[Row::ghost(), row(a, 0x1000_00A1), row(b, 0x1000_00B2)]);
        sp.copy_rows();
        sp.spawn_entities();
        sp.records = vec![record(1, a), record(2, b)];
        assert!(sp.bind_record(1) && sp.bind_record(2));
        let pose = |y: f32| ssx_assets::ghosts::GhostPose {
            trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
            trajectory_position: [0.0, y, 30.0],
            rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
            translations: [[0.0; 3]; 12],
            flags: 0,
            classic_rig: false,
            velocity: [0.0; 3],
            snow_spray_carving: [0.0; 3],
            snow_spray_speed: 0.0,
            landing_impact: 0.0,
            snow_coverage: 0.0,
            snow_coverage_code: 0,
            depth_below_snow: 0.0,
            velocity_code: 0,
            ground_normal: [0.0; 3],
        };
        for (key, y) in [(1, -100.0), (2, 40.0)] {
            for t in [0.0, 1.0] {
                assert!(sp.push_pose(key, ssx_assets::ghosts::playback::PoseEntry { time: t, pose: pose(y) }));
            }
        }
        sp.set_ring_times();
        sp.record_presence();
        let entries = [1, 2].map(|k| sp.entry_of(Holder::Record(k)).expect("bound"));
        let mut race = BotRace { spawner: Some(sp), ..BotRace::default() };
        race.track_pooled_entities();
        race.collect_streamed_rivals(true);
        let mut feed = HudFeed::default();
        feed.pool_names[entries[0]] = Some("FirstRider".into());
        feed.pool_names[entries[1]] = Some("ARiderWithALongerTag".into());
        let inputs: Vec<_> =
            race.streamed_rival_slots().map(|(_, e)| Some(race.streamed_rivals.input(e, |_| false))).collect();
        let progress = [RacerProgress { finish_ms: Some(61_000), ..Default::default() }, RacerProgress::default()];
        let mut v = UiValues::new();
        let racers = feed.streamed_entrants(&v, &race, &inputs, &progress);
        assert_eq!(
            racers.iter().map(|r| (r.name.as_str(), r.active, r.y)).collect::<Vec<_>>(),
            [("FirstRider", true, Some(-100.0)), ("ARiderWithALongerTag", true, Some(40.0))]
        );
        let mut loc = Localization::empty(crate::game::loc::Language::English);
        let player = RaceEntrant { name: "me".into(), active: true, y: Some(60.0), ..Default::default() };
        race_update(&mut v, &mut loc, EventType::RaceGhosts, &player, &racers, (100.0, -100.0), true);
        let rows: Vec<_> = v.rows(id::LEADERBOARD).iter().map(|r| (r.name.clone(), r.value)).collect();
        assert_eq!(rows, [("TXT_HUDMESSAGE_F".into(), 61_000), ("ARiderWithALonge".into(), 640), ("me".into(), 660)]);
        assert!(v.bool(id::EXPLORE_LEADERBOARD_IS_ACTIVE));
        // outside a head-to-head event the score manager collects none of them: the player alone writes no rows
        race.collect_streamed_rivals(false);
        let none = feed.streamed_entrants(&v, &race, &inputs, &progress);
        assert!(none.is_empty());
        let mut w = UiValues::new();
        race_update(&mut w, &mut loc, EventType::RaceGhosts, &player, &none, (100.0, -100.0), false);
        assert!(!w.bool(id::EXPLORE_LEADERBOARD_IS_ACTIVE));
    }

    /// 0x824CD2A0 takes a bot's recorded score from the flow manager's bot list (0x82577BA8), the drawn row's raw
    /// `score` (0x8247ED74), and its live points from its racer slot: a rivals patch of the row (here 2 500 000 against
    /// the replay's 7 742 509, `chapter_4_drop_gen_2`'s Zoe row 967363868) moves the board's target with the results'.
    #[test]
    fn a_trick_bots_recorded_score_is_its_rows() {
        use ssx_physics::Vec3;
        use ssx_physics::session::bots::{Bot, BotClock, BotRace, BotRequest, RacerName};
        let header =
            ssx_formats::ghost::UserHeader { gamertag: String::new(), gear_flags: 0, score: 7_742_509, build: 0 };
        let replay = ssx_assets::ghosts::GhostReplay {
            id: 967_363_868,
            header,
            posi: ssx_assets::ghosts::Track { times: vec![0.0], samples: vec![[0.0; 3]] },
            gmpy: ssx_assets::ghosts::Track { times: Vec::new(), samples: Vec::new() },
            scor: ssx_assets::ghosts::Track { times: vec![0.0], samples: vec![0.0] },
        };
        let request = BotRequest {
            ghost_id: 967_363_868,
            ghost_type: ssx_physics::session::bots::GHOST_TYPE_DISC,
            start_slot: 3,
            character: 0x405D_C1D5,
            catchup: 0,
            racer_type: 1,
            racer_kind: 1,
            collision: true,
            tint: 0,
            score: 2_500_000,
            name: RacerName::Character,
        };
        let bot = Bot {
            request,
            replay,
            playback: ssx_assets::ghosts::GhostPlayback::new(),
            curve: None,
            clock: BotClock::default(),
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            pose: None,
            factor: 1.0,
            lead: 0.0,
            height_left: f32::MAX,
            finish_ms: None,
            removed: false,
            kept: None,
            ended: None,
            entry: None,
            slot: 0,
            present: false,
            trigger_wipeout: false,
            player_is_grinding: false,
            in_air: false,
            avoid_grind_collision: false,
            player_location: Vec3::ZERO,
            player_velocity: Vec3::ZERO,
            contacts: 0,
            wipeout: None,
            idle: None,
            warp: ssx_physics::helicopter::WarpState::default(),
        };
        let race = BotRace { bots: vec![bot], scores: vec![2_500_000], ..BotRace::default() };
        let racers = vec![RaceEntrant { name: "Zoe".into(), picture: "zoe.dds".into(), ..Default::default() }];
        let live = [ssx_physics::event::RacerProgress { points: 6_500.0, ..Default::default() }];
        let bots = trick_bots(&race, racers, &live);
        let zoe = TrickBot { name: "Zoe".into(), picture: "zoe.dds".into(), live: 6_500.0, recorded: 2_500_000 };
        assert_eq!(bots, [zoe]);
        assert_eq!(bots[0].recorded, race.scores[0], "the board's target is the results' bot score");
    }
}
