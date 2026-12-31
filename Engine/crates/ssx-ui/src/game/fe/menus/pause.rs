//! The pause menu (`Docs/research/frontend.md` §16, §16.1): the game's START handling (0x82380D30, `DAT_837DB184`),
//! the pause manager ([`PauseManager`], `[0x838AB8F0]`: eighteen reasons, update 0x82373B68, begin 0x823D2590 / end
//! 0x823D2D40), the `pausemenu` provider (constructor 0x825D2D90, vtable 0x8207F998, destructor 0x825D2028; actions
//! 0x825D29C0) and the gameactions provider's `doRestart` / `doQuit` (0x825F2570 / 0x825F1FC0).

use ssx_config::port_options::MenuFocus;

use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{FeEnv, FrontEnd, savemgr, screens};

pub const PAUSE_IS_IN_PAUSE_MENU: u16 = 0x1B9;
pub const PAUSE_IS_EXITING_BE: u16 = 0x1BA;
pub use crate::game::values::id::PAUSE_MENU_DISABLE;
pub const POPUP_IS_ACTIVE: u16 = 0x1C1;
pub const SETTINGS_IS_IN_PAUSE_MENU: u16 = 0x1F3;
pub const RESTART_NEVER_SHOW_AGAIN: u16 = 0x9D;
pub const LOADING_IN_LOADING_SCREEN: u16 = 0x1AE;
pub const LIVEEVENT_REMAINING_MS: u16 = 0x18F;
pub const HUD_NIS_PROMPT_ACTIVE: u16 = 0x112;
/// `chapter_1_drop_h2h` (the key at 0x83804DC4).
pub const FIRST_TUTORIAL: u32 = 0xE389_832F;

/// A request of the UI to the game around it (the messages the providers post to the game side). The pause itself
/// is no request: the host steps the pause manager ([`FrontEnd::pause_step`]) at the start of each of its frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GameRequest {
    /// The FE manager's +0x3C (message 0xB0E2239A {2}: `doRestart`, `A_GameRestart`; `FENotificationRestartGameplay`
    /// 0x5A5A5C39 has the live event manager's 0x8241C488 as its one listener): the event starts over; `update` is the
    /// FE update it was asked in ([`super::FrontEnd::updates`]), from which the restart's frame-state switches count
    /// (`Docs/architecture/game-shell.md` §6).
    Restart { update: u64 },
    /// `FENotificationPendingQuitBE` (0xCFFD4E8B, `doQuit` / `doContinue`): the level is left.
    Quit,
    /// The settings were committed (before the FE manager's save, [`savemgr::fe_manager_save`]): the controller
    /// scheme goes to the save's front-end chunk (`SETTINGS_GAMEPLAY_ControllerScheme` 0x1F0), the audio values to the
    /// audio store and the engine.
    SaveSettings,
    /// The Project Avalanche menu's Exit, confirmed: the game closes (a port request; the console game has none).
    ExitGame,
}

/// The pause manager's reasons (its request bytes +0…+0x11) and the messages that write them (handlers
/// 0x82373D50…0x82373E98, registered by 0x82376CE8).
pub mod reason {
    /// 0xC7F19472 (0x82373E88): set. Its one sender is the live event manager's online notice (0x8242C018 → 0x8243BD98,
    /// [`crate::game::liveevents::disconnect::notice_posted`]); its one reader the loop stage's step 0x8236EA70.
    pub const R2: usize = 2;
    /// 0x302B4E17 {+0x10} (unless it is active and the value set), 0xF19EE57A with UI 0x1B8 set: the system's own UI
    /// over the game (`XN_SYS_UI`, [`crate::game::fe::pads::system_ui`]).
    pub const SYSTEM_UI: usize = 3;
    /// 0x748C6DE4 {+0x10}: the player's pad lost (the app's poll 0x82366B88, [`crate::game::fe::pads::poll`]).
    pub const PAD_LOST: usize = 4;
    /// 0xC3F77F89 {b}: START on the HUD (0x82380C30) sets it, the pause menu's end clears it (the FE manager's
    /// event 0xE).
    pub const START: usize = 5;
    /// 0xDAE83AFD {b}.
    pub const R7: usize = 7;
    /// 0x8555B458 / 0x04B8891D set, 0x597CC6AD / 0x3326F38E clear.
    pub const R8: usize = 8;
    /// 0x0DFB197C sets, 0xD15C1481 clears.
    pub const R9: usize = 9;
    /// 0x9671760E sets (`TutorialPopup_Show` 0x824D5F40), 0x389CAC7F clears (the FE manager's event 0x14).
    pub const TUTORIAL_POPUP: usize = 0xB;
    /// 0x4D02823D {0} sets, {1} clears.
    pub const R14: usize = 0xE;
    /// `FLOW_PlayMovie` (0x079F8094) sets, the movie queue's end (0x12BB1ACC) clears.
    pub const MOVIE: usize = 0xF;
    /// 0x34A67757 {b == 1}: the FE manager's +0x80 (the pause menu leaving the event, 0x825D2830).
    pub const LEAVING: usize = 0x10;
    pub const COUNT: usize = 0x12;
}

/// The game's pause manager: the reasons asked for (+0…+0x11), the active ones (+0x1F…) and the paused byte (+0x1E).
/// The other reasons' senders (the movies during a level, 8 / 9 / 0xE) are not ported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PauseManager {
    pub requests: [bool; reason::COUNT],
    pub active: [bool; reason::COUNT],
    pub paused: bool,
}

impl PauseManager {
    /// A message handler's write.
    pub fn set(&mut self, reason: usize, on: bool) {
        self.requests[reason] = on;
    }

    /// 0x82373AD0: the reason is active or asked for.
    pub fn asked(&self, reason: usize) -> bool {
        self.active[reason] || self.requests[reason]
    }

    /// The update (0x82373B68): the asked reasons become the active ones, paused = any (the refusing callback
    /// 0x823CE990 answers 1; the per-pad bytes +0x12… and the pad index +0x1A / +0x1C, 0x823739D0, have no writer;
    /// `frontend.md` §16.1). Returns the paused byte when it changed (begin 0x823D2590 / end 0x823D2D40).
    pub fn update(&mut self) -> Option<bool> {
        let was = self.paused;
        self.active = self.requests;
        self.paused = self.requests.iter().any(|&r| r);
        (was != self.paused).then_some(self.paused)
    }

    /// The loop stage's test of the pause (0x8236EA70 at `0x8236EA9C`…`0x8236EAB8`): the paused byte +0x1E set and
    /// reason 2 not active (0x82373AC0 reads +0x1F + reason, the active bytes): the loop's step is then its delta
    /// unscaled (`ssx_physics::session::loop_step`).
    pub fn holds_without_reason_2(&self) -> bool {
        self.paused && !self.active[reason::R2]
    }

    /// The begin's input test (0x823D2590): with one of these reasons active the pads' A / BACK / START (0xC010) not
    /// held at the begin are locked by the end (0x82BD6CA8, +0x2C) until their next press edge (0x82BD6F50).
    pub fn locks_input(&self) -> bool {
        [3, 4, 5, 6, 8, 9, 10, 0xB, 0xC, 0xD, 0xE, 0xF].iter().any(|&r| self.active[r])
    }

    /// The begin's audio event (0x823D2590 → 0x83084BC8, 0xC225AE47 {byte}; the end 0xEA473DCC): with the tutorial
    /// popup's reason the speech and the music keep playing (`audio.md`).
    pub fn audio_event(&self) -> Option<bool> {
        [3, 4, 5, 6, 0xB, 0xC, 0xD, 0xE].iter().any(|&r| self.active[r]).then_some(self.active[reason::TUTORIAL_POPUP])
    }

    /// Message 0x302B4E17 {shown} (the system UI, `XN_SYS_UI`): its handler 0x82373E60 drops an open while reason 3
    /// is active (its copy +0x22); a close always writes.
    pub fn system_ui_message(&mut self, shown: bool) {
        if !(shown && self.active[reason::SYSTEM_UI]) {
            self.set(reason::SYSTEM_UI, shown);
        }
    }

    /// 0xF19EE57A's handler 0x82373EA8: with the system UI up (UI 0x1B8) and reason 3 not active, reason 3. Whether it
    /// was set.
    pub fn hud_ready(&mut self, system_ui: bool) -> bool {
        let set = system_ui && !self.active[reason::SYSTEM_UI];
        if set {
            self.set(reason::SYSTEM_UI, true);
        }
        set
    }

    /// A level's start or end: the manager is made new with the level's frame state.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The pause state: the game state's flags and the `pausemenu` provider's.
#[derive(Clone, Debug, Default)]
pub struct Pause {
    /// The provider is alive (the `pausemenu` view model loaded).
    pub active: bool,
    /// The game state's +0xEEC: the menu asked to resume.
    pub resume_requested: bool,
    /// +0x88: leaving the event (restart / quit saved).
    pub leaving: bool,
    /// +0x89: the leave is a restart (else a quit).
    pub restart: bool,
    /// +0x8A: the settings were opened from the menu.
    pub settings: bool,
    /// +0x8B: restarting is allowed (the list's restart entry enabled).
    pub restart_enabled: bool,
    /// A network session's Players screen was opened from the menu (port feature): the pause holds as for the
    /// settings (+0x8A).
    pub players: bool,
    /// The packages' menus were opened from the menu (port feature, `ava::mods`): the pause holds as for the settings.
    pub mods: bool,
    /// The `eventAdvance` of the item last picked since the pause began ([`pause_menu`]; the port's option
    /// [`MenuFocus::LastItem`], the game keeps none).
    pub last: Option<&'static str>,
}

/// Whether restarting is allowed (the game interface's +0x6C, 0x8240D330 with +0x64 0x8240D160: the game mode 3, then
/// UI 0x18F at least 60 000 as an unsigned word: `subfc` / `subfze` at `0x8240D37C`…`0x8240D380`, so a count past
/// 2^31 ms, which the clock's 32-bit product gives, still allows it); never in a network session's level, whose drop
/// and riders are the server's (port feature: a session's menu offers no restart, `ava::session::pause`).
pub fn restart_allowed(fe: &FrontEnd, values: &crate::game::values::UiValues) -> bool {
    // Docs/architecture/multiplayer.md §6.4, §10.9; Docs/research/ridernet/r08c-x10-global-event-racers.md
    // PORT(choice): a network session's menu has no restart at all (its items are Resume, Players, Settings, Leave
    // server): the session's drop and riders are the server's. The console had no network sessions: its online play is
    // asynchronous, a Global Event's racers are the roster's ghosts (0x82425150, spawned by 0x82503940), and in a live
    // event (game mode 3) the game disables the restart entry only with under a minute left (LIVEEVENT_REMAINING_MS
    // < 60 000, 0x8240D330 with +0x64 0x8240D160), which the port keeps.
    !fe.network_session && (fe.game_mode != 3 || values.int(LIVEEVENT_REMAINING_MS) as u32 >= 60_000)
}

/// The game's input while a drop runs (0x82380D30): START on the HUD pauses (0x82380C30); a requested resume on the
/// pause screen unpauses once no popup is up.
pub fn game_input(fe: &mut FrontEnd, env: &mut FeEnv, start: bool) {
    if fe.screen == screens::id::HUD && start {
        pause_menu(fe, env);
    } else if fe.screen == screens::id::PAUSE && fe.pause.resume_requested && !env.values.bool(POPUP_IS_ACTIVE) {
        fe.pause.resume_requested = false;
        // 0xC3CF3A7C {0} → the FE manager's 0x82407538 posts `Unpause` as it is (0x82407468): the `pausemenu`
        // provider's (its constructor 0x825D2D90 registers it)
        fe.note("pause: 0xC3CF3A7C {0} → 0x82407538: Unpause");
        fe.game_actions.push(("Unpause".into(), crate::game::fe::ActionParam::default()));
    }
}

/// 0x82380C30: START's pause on the HUD (also for a lost pad 0x82380E70 and the system UI 0x82380E38): unless 0x1AE or
/// 0x1BB, 0xC3F77F89 {1} (reason 5) and 0xC3CF3A7C {1} → the FE manager's 0x82407538 posts `Pause` as it is
/// (0x82407468): the `hud` provider's `GoToScreen(0x1E)` ([`crate::game::fe::hud_provider::action`]), delivered when the
/// call that asked returns. Whether it posted.
pub fn pause_menu(fe: &mut FrontEnd, env: &mut FeEnv) -> bool {
    if env.values.bool(LOADING_IN_LOADING_SCREEN) || env.values.bool(PAUSE_MENU_DISABLE) {
        return false;
    }
    fe.game_pause.set(reason::START, true);
    fe.pause.last = None;
    fe.note("pause: 0xC3F77F89 {1} (pause reason 5), 0xC3CF3A7C {1} → 0x82407538: Pause");
    fe.game_actions.push(("Pause".into(), crate::game::fe::ActionParam::default()));
    true
}

/// The view event `Unpause` (the provider's action handler): `GoToScreen(0x37)`.
fn unpause(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.pause.active {
        fe.go_to_screen(env, screens::id::HUD);
    }
}

/// The provider's constructor (0x825D2D90).
pub fn activate(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.pause.active = true;
    fe.pause.leaving = false;
    fe.pause.restart = false;
    fe.pause.settings = false;
    fe.pause.players = false;
    fe.pause.mods = false;
    fe.pause.restart_enabled = restart_allowed(fe, env.values);
    env.values.set_bool(PAUSE_IS_IN_PAUSE_MENU, true);
    env.values.set_bool(PAUSE_IS_EXITING_BE, false);
    fe.note("pause menu: FE manager event 0xB (0x329E66FA {2}, audio event 0x8BE0E597 {1, 0, 0})");
    fe.messages.push(crate::game::fe::FeMessage::PopupState(2));
    fe.messages.push(crate::game::fe::FeMessage::PauseMenuAudio { opened: true, leaving: false, closed: false });
    fe.publish.push("dp_pause_menu_data".into());
    fe.publish.push("dp_pause_menu_index".into());
}

/// The provider's destructor (0x825D2028), when the `pausemenu` view model unloads.
pub fn deactivate(fe: &mut FrontEnd, env: &mut FeEnv) {
    if !fe.pause.active {
        return;
    }
    fe.pause.active = false;
    if !fe.pause.settings && !fe.pause.players && !fe.pause.mods {
        closed(fe, env);
    }
    // 0x825D2028's tail: a provider that leaves the event (+0x88) says so (the tutorial popup's update drops its
    // popups on it, 0x825BE868)
    if fe.pause.leaving {
        env.values.set_bool(PAUSE_IS_EXITING_BE, true);
    }
    // its listener member +0x8C destroyed (0x825D2390 → 0x825D3158): the save's end handler 0x825D2830 off the list
    savemgr::owner_destroyed(fe, savemgr::Listener::Pause);
}

/// The pause is over with its menu (0x825D2028's part without +0x8A).
fn closed(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.pause.leaving {
        fe.note("pause menu closed: FE manager event 0xD (0x329E66FA {3}, audio event 0x8BE0E597 {0, 1, 0})");
    } else {
        fe.game_pause.set(reason::START, false);
        fe.note(
            "pause menu closed: FE manager events 0xE (0xC3F77F89 {0}: reason 5 off), 0xC (0x329E66FA {3}, audio \
             event 0x8BE0E597 {0, 0, 1})",
        );
    }
    // the FE manager's events 0xC / 0xD (0x82406AA0) both post 0x329E66FA {3}; the audio event 0x8BE0E597 tells
    // them apart: 0xD {0, 1, 0} (leaving), 0xC {0, 0, 1} (closed)
    fe.messages.push(crate::game::fe::FeMessage::PopupState(3));
    let leaving = fe.pause.leaving;
    fe.messages.push(crate::game::fe::FeMessage::PauseMenuAudio { opened: false, leaving, closed: !leaving });
    env.values.set_bool(SETTINGS_IS_IN_PAUSE_MENU, false);
}

/// The nav event of [`close_for_results`]: from any screen of the pause to the HUD, its questions closed.
pub const CLOSE: &str = "ava_pause_close";

/// The pause ends for a round's results, whatever of it is up: the menu, one of its screens, a question.
// PORT(choice): a session's ride goes on under a player's pause menu, so its round can end there: the menu closes and
// the results come, which the game's navigation opens from the HUD alone (`go_to_explore_results` of `ssxgame.nav` in
// `HUD`'s `init`). A player already leaving (its save under way) leaves. The console had no session: its pause holds
// the ride and the event's clock (its paused frames run the score manager alone).
pub fn close_for_results(fe: &mut FrontEnd, env: &mut FeEnv) {
    let leaving = fe.pause.leaving || fe.savemgr.listening(savemgr::Listener::Pause);
    if !fe.game_pause.asked(reason::START) || leaving {
        return;
    }
    let p = &mut fe.pause;
    (p.settings, p.players, p.mods, p.resume_requested) = (false, false, false, false);
    env.values.set_bool(POPUP_IS_ACTIVE, false);
    env.values.set_bool(PAUSE_IS_IN_PAUSE_MENU, false);
    fe.note("pause menu: closed for the round's results");
    // (the menu's own unload ends the pause; under one of its screens the menu is unloaded already)
    if !fe.pause.active {
        closed(fe, env);
    }
    fe.go_to_screen_by(env, screens::id::HUD, CLOSE);
}

/// The update (0x825D1EA8): the list again when restarting becomes allowed or not.
pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    if !fe.pause.active {
        return;
    }
    let allowed = restart_allowed(fe, env.values);
    if allowed != fe.pause.restart_enabled {
        fe.pause.restart_enabled = allowed;
        fe.publish.push("dp_pause_menu_data".into());
    }
}

/// The provider's actions (0x825D29C0).
pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    match action {
        // the name its constructor 0x825D2D90 registers (the `.dd`'s `A_GameUnpause` no constructor registers)
        "Unpause" => unpause(fe, env),
        "A_GameResume" => {
            fe.pause.leaving = false;
            fe.pause.restart = false;
            fe.pause.resume_requested = true;
            env.values.set_bool(POPUP_IS_ACTIVE, false);
            env.values.set_bool(PAUSE_IS_IN_PAUSE_MENU, false);
        }
        "A_GameRestartStage" => {
            fe.pause.last = Some("RestartStage");
            if env.values.bool(RESTART_NEVER_SHOW_AGAIN) {
                fe.pause.restart = true;
                save_and_leave(fe, env);
            } else {
                env.values.set_bool(POPUP_IS_ACTIVE, true);
                env.nav_events.push("go_to_restart_popup".into());
            }
        }
        "A_GameQuitStage" => {
            fe.pause.last = Some("QuitStage");
            env.values.set_bool(POPUP_IS_ACTIVE, true);
            env.nav_events.push("go_to_quit_popup".into());
        }
        "A_GameSettings" => {
            fe.pause.last = Some("A_GameSettings");
            env.values.set_bool(SETTINGS_IS_IN_PAUSE_MENU, true);
            fe.pause.settings = true;
            env.nav_events.push("go_to_settings_menu".into());
        }
        "A_GameShowObjective" => {
            fe.pause.last = Some("ShowObjective");
            env.values.set_bool(POPUP_IS_ACTIVE, true);
            env.nav_events.push("go_to_show_objective".into());
        }
        _ => {}
    }
}

/// The provider's nav actions; whether the name was one.
pub fn nav_action(fe: &mut FrontEnd, env: &mut FeEnv, name: &str) -> bool {
    match name {
        "do_event_quit" | "do_event_restart" | "do_restart_never_show_again" => {
            env.values.set_bool(POPUP_IS_ACTIVE, false);
            if name == "do_restart_never_show_again" {
                env.values.set_bool(RESTART_NEVER_SHOW_AGAIN, true);
                fe.pause.leaving = true;
            }
            fe.pause.restart = name != "do_event_quit";
            fe.note(format!("pause menu: {name} (statistics counter 1)"));
            save_and_leave(fe, env);
            // the busy icon's loading count of kind 1 (0x82586278(1); taken off by the staging's loading screen), not
            // on the restart without its popup
            fe.busy.add(env, crate::game::fe::busy::PAUSE_LEAVE);
        }
        "do_close_popup" => env.values.set_bool(POPUP_IS_ACTIVE, false),
        _ => return false,
    }
    true
}

/// 0x825D2920: its end's handler registered (0x825D2830 on message 0x5989A7BA, [`save_ended`]; it stays registered
/// until the provider's destructor, [`deactivate`]), the camera's type into the profile (the FE manager's +0xC0,
/// [`crate::game::fe::flow::store_camera_type`]), then the FE manager's save (+0xC4, [`savemgr::fe_manager_save`]); the
/// menu stays, the input locked, until the save's end.
fn save_and_leave(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.note("pause menu: save (FE manager +0xC0, +0xC4), its end's handler 0x825D2830 registered");
    fe.savemgr.listen(savemgr::Listener::Pause);
    // +0xC0 (0x82401D28 → 0x82399190): the camera's type into the profile before the save
    crate::game::fe::flow::store_camera_type(fe);
    savemgr::fe_manager_save(fe, env);
}

/// 0x825D2830, the pause menu's handler of the FE manager's save's end (message 0x5989A7BA): +0x88 set, the FE
/// manager's +0x80(1) (message 0x34A67757 {1}: the pause's reason 0x10), the UI values 0x1B9 and 0x112, message
/// 0x576B3006, then the restart stage (0x3F, +0x89 set by `do_event_restart` 0x825D2C58 and
/// `do_restart_never_show_again` 0x825D2CD8) or the quit stage (0x40, `do_event_quit` 0x825D2BE0).
pub fn save_ended(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.pause.leaving = true;
    fe.game_pause.set(reason::LEAVING, true);
    fe.note("pause menu: FE manager +0x80(1) (0x34A67757 {1}: reason 0x10), SplashScreenDisplayMessage (0x576B3006)");
    env.values.set_bool(PAUSE_IS_IN_PAUSE_MENU, false);
    env.values.set_bool(HUD_NIS_PROMPT_ACTIVE, false);
    let screen = if fe.pause.restart { screens::id::RESTART_STAGE } else { screens::id::QUIT_STAGE };
    fe.go_to_screen(env, screen);
}

/// The gameactions provider's nav action `doRestart` (thunk 0x825F25F0 → 0x825F2570): `FENotificationRestartGameplay`
/// (0x5A5A5C39 on `[0x8391B984]`, `0x825F258C`…`0x825F25A4`: the live event manager's 0x8241C488 clears +0x3FF in game
/// mode 3), then the FE manager's +0x3C ([`game_restart`], `0x825F25A8`…`0x825F25B8`).
pub fn do_restart(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.note("FENotificationRestartGameplay (0x5A5A5C39)");
    use crate::game::liveevents::disconnect::{FeNotification, post};
    post(fe, FeNotification::RestartGameplay);
    game_restart(fe, env);
}

/// The FE manager's +0x3C (0x824047E0): message 0xB0E2239A {2} (`0x82404820`…`0x8240484C`) to its listeners — the FE
/// meta manager's level message (case 2) and the live event manager's 0x824285C0 ([`FrontEnd::level_messages`]). The
/// `gameactions` provider's `A_GameRestart` (0x825F2D78's branch `0x825F2DE0`…`0x825F2DFC`) calls it alone.
pub fn game_restart(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.note("FE manager +0x3C (0x824047E0): message 0xB0E2239A {2}");
    fe.requests.push(GameRequest::Restart { update: fe.updates });
    fe.level_messages.push(2);
    // (case 2 stops the profile's stopwatch and clears +0xF53, 0x82390EE4 / 0x82390F04; the restart's
    // `MsgGameReset` 0xA04EFC6F stops it again, 0x8238D2E0)
    fe.playtime.race_end(crate::game::fe::playtime::time_base());
    // (case 2's geotag manager restart, 0x82440B10 at 0x82390F64)
    fe.geocache_calls.push(crate::game::geocache::Call::Restart);
    // (then the game mode's slot +0x10 with FE+0xFB8, 0x82390F78…0x82390F98: Explore's, World Tour's and free ride's
    // branch-0 request)
    crate::game::records::restart::mode_slot(fe, false);
    // (the level message's case 2: the start due again, +0xF51 set and +0xF52 clear — the HUD comes back through
    // the restarted level's streaming report, `flow::stream_ready`)
    fe.level_start.due = true;
    fe.level_start.streamed = false;
    // (the level starts over in its start state: the HUD shown after the restart stage has no element until the
    // race starts again)
    crate::game::hud::level_start(env.values, fe.level_start.nis);
    // The pause manager stays as the menu left it (its reasons 5 and 0x10) through the last `FSGameSimulationBE`
    // step; the switch out of it frees the manager (0x823D1198) and the switch back in makes it new (0x823D1660 →
    // 0x82376FC8): the host's switch into the simulation resets it (`game-shell.md` §6).
}

/// The pause menu's Mods item (`avamodspause`'s action, port feature): the packages' menus, over the pause as the
/// settings (the ride stays paused; in a network session the ride steps on under it, as under the Players screen).
pub fn mods(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    if action != crate::game::fe::ava::mods::PAUSE_ACTION || !fe.pause.active || !mods_item(fe) {
        return;
    }
    fe.pause.last = Some(crate::game::fe::ava::mods::PAUSE_ACTION);
    fe.pause.mods = true;
    crate::game::fe::ava::mods::open(fe, env, crate::game::fe::ava::mods::Origin::Pause);
}

/// The menu shows the Mods item: the port's screens are on and a package has a menu.
pub fn mods_item(fe: &FrontEnd) -> bool {
    fe.ava.hub.on && fe.ava.mods.listed()
}

/// The menu's items (`dp_pause_menu_data`, 0x825D1B48): Resume, restart (+0x8B), settings, the objective (with a HUD
/// title), quit; restart and quit not on `chapter_1_drop_h2h` — each its text key, enabled, its `eventAdvance`.
fn items(fe: &FrontEnd) -> Vec<(&'static str, bool, &'static str)> {
    let drop = fe.current_drop;
    let full = drop != FIRST_TUTORIAL;
    let objective = fe.career.event(drop).is_some_and(|e| !e.hud_title.is_empty());
    let mut items = vec![("TXT_PAUSE_MENU_HEADING", true, "Resume")];
    // (a watcher has no ride to start over)
    if full && !fe.ava.spectate.watching {
        let key = if fe.pause.restart_enabled { "TXT_PAUSE_MENU_RESTART" } else { "TXT_PAUSE_MENU_RESTART_DISABLED" };
        items.push((key, fe.pause.restart_enabled, "RestartStage"));
    }
    items.push(("TXT_PAUSE_MENU_SETTINGS", true, "A_GameSettings"));
    // PORT(choice): with a package that has a menu, the pause menu lists Mods after Settings (the packages' menus,
    // `ava::mods`); the game's list is Resume, Restart, Settings, the objective, Quit (0x825D1B48) and has no mods.
    if mods_item(fe) {
        items.push(("TXT_AVA_PAUSE_MODS", true, crate::game::fe::ava::mods::PAUSE_ACTION));
    }
    // PORT(choice): an offline ride's pause menu lists Photo after Mods (the photo camera, `ava::photo`; round
    // modcam1) when the port's screens are on and the ride's chase camera has its target; the console's pause menu has
    // no camera.
    if crate::game::fe::ava::photo::item(fe) {
        items.push((crate::game::fe::ava::photo::ITEM, true, crate::game::fe::ava::photo::PAUSE_ACTION));
    }
    if let Some(key) = crate::game::fe::ava::spectate::item(fe) {
        items.push((key, true, crate::game::fe::ava::spectate::PAUSE_ACTION));
    }
    if objective {
        items.push(("TXT_CAM_OBJECTIVE_TITLE", true, "ShowObjective"));
    }
    if full {
        items.push(("TXT_PAUSE_MENU_QUIT", true, "QuitStage"));
    }
    // (round modfe2) the entries a package hides left out (`ssx_content::ui::flow::menus`, the menu `pause`); the
    // port's own items stay
    items.retain(|&(_, _, advance)| {
        ENTRIES.iter().find(|(a, _)| *a == advance).is_none_or(|(_, e)| fe.shown("pause", e))
    });
    items
}

/// (round modfe2) The disc's items' `eventAdvance` → their entries' stable names (`ssx_content::ui::flow::menus`).
pub const ENTRIES: [(&str, &str); 5] = [
    ("Resume", "resume"),
    ("RestartStage", "restart"),
    ("A_GameSettings", "settings"),
    ("ShowObjective", "objective"),
    ("QuitStage", "quit"),
];

/// `dp_pause_menu_index`: the provider's focus +0x84, which only its constructor writes, 0 (0x825D3070; the publisher
/// 0x825D1FA8 reads it) — the menu opens on Resume.
fn menu_index(fe: &FrontEnd) -> usize {
    match fe.menu_focus {
        MenuFocus::FirstItem => 0,
        // PORT(choice): the option "Menus: the last item picked" focuses the item last picked since the pause began
        // (Settings, the objective, a restart or quit that was not confirmed; a network session's Players and Leave)
        // while it is enabled; the game's pause menu always opens on Resume (+0x84 = 0 from 0x825D3070).
        MenuFocus::LastItem => fe.pause.last.and_then(|last| last_picked(fe, last)).unwrap_or(0),
    }
}

/// The place of the item `last` in the menu's list, while it is enabled.
fn last_picked(fe: &FrontEnd, last: &str) -> Option<usize> {
    #[cfg(feature = "net")]
    if fe.network_session {
        return crate::game::fe::ava::session::pause::items(fe).iter().position(|(_, advance)| *advance == last);
    }
    items(fe).iter().position(|&(_, enabled, advance)| advance == last && enabled)
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut crate::game::loc::Localization, dp: &str) -> Option<Value> {
    match dp {
        "dp_pause_menu_index" => Some(Value::Number(menu_index(fe) as f64)),
        // a network session's own items (port feature)
        #[cfg(feature = "net")]
        "dp_pause_menu_data" if fe.network_session => Some(crate::game::fe::ava::session::pause::build(fe, cx, loc)),
        "dp_pause_menu_data" => {
            let mut out = Vec::new();
            for (key, enabled, advance) in items(fe) {
                let o = Value::Object(cx.new_object());
                let _ = cx.set_member(&o, "strItem", Value::str(&loc.text(key)));
                let _ = cx.set_member(&o, "bEnabled", Value::Bool(enabled));
                let _ = cx.set_member(&o, "bFocusable", Value::Bool(false));
                let _ = cx.set_member(&o, "eventAdvance", Value::str(advance));
                out.push(o);
            }
            Some(Value::Object(cx.new_array(out)))
        }
        _ => None,
    }
}
