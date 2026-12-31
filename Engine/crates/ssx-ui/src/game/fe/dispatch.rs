//! What the views ask: providers activated and deactivated, the movies' actions and data actions, the nav's C++
//! actions.

use super::*;
use crate::game::signin::reconnect;

impl FrontEnd {
    /// A view model's providers start (the factory 0x82596848 constructs one provider per name of the `.vm` and
    /// calls its vtable +0x14 when the view model loads).
    pub fn activate(&mut self, env: &mut FeEnv, provider: &str, view_model: &str) {
        match provider {
            "bootflow" => boot::activate(self, env),
            "menuhub" => menu::activate(self, env),
            "globe" => globe::activate(self, env, view_model),
            "gamemodes" => globe::activate_modes(self, env, view_model),
            "equipment" => equipment::activate(self, env),
            "equipmentloading" => loading::activate(self, env, view_model),
            "userdata" => self.publish.push("dp_user_data".into()),
            "activityfeed" => user::activate_feed(self, env),
            "pausemenu" => pause::activate(self, env),
            "postracemenu" => postrace::activate(self, env),
            "settings" => settings::activate(self, env),
            "unlocks" => unlocks::activate(self, env),
            // its activation 0x825C8AD0 (the constructor cleared its hint wait +0xC3, `FrontEnd::construct`)
            raceresults::PROVIDER => raceresults::activate(self),
            "tutorialpausemenu" => tutorial_pause::activate(self),
            "tutorial" => self.tutorial_ui = true,
            "badges" => badges::activate(self),
            "activityfeedfriend" => ridernet::friends::activate(self, env, view_model),
            "credits" => self.publish.push(credits::DP.into()),
            "avakeyboard" => ava::keyboard::activate(self),
            "avahub" => ava::hub::activate(self, env),
            "avacredits" => self.publish.push(ava::credits::DP.into()),
            "avaoptions" => ava::options::activate(self, view_model),
            // maps (M8b)
            "avamaps" => ava::maps::activate(self, env),
            "avaevents" => ava::events::activate(self, env),
            ridernet::event_join::PROVIDER => ridernet::event_join::activate(self),
            ridernet::event_share::PROVIDER => {
                self.event_share.up = true;
                self.publish.push(ridernet::event_share::DP.into());
            }
            "avamodmenu" => ava::mods::activate(self),
            #[cfg(feature = "net")]
            "avaserverbrowser" => ava::browser::activate(self, env),
            #[cfg(feature = "net")]
            "avabrowserfilters" => ava::browser::filters::activate(self),
            #[cfg(feature = "net")]
            "avaplayers" => ava::session::players::activate(self),
            #[cfg(feature = "net")]
            "avachat" => ava::session::chat::activate(self),
            #[cfg(feature = "net")]
            "avastandings" => ava::session::standings::activate(self, true),
            #[cfg(feature = "net")]
            "avaquickchat" => ava::session::chat::quick_activate(self),
            "music" => music::activate(self, env),
            // screens revived by a package (modscreens1)
            "quicktrack" => quicktrack::activate(self, env),
            "awards" => awards::activate(self),
            // `wallmenu` (0x825A85A0): its entries, or with none or `USER_onlinestatus` (0x22F) ≠ 2 the screen
            // `WALL_DestScreenIfBypassingWall` (0x232)
            "wallmenu" => wallmenu::activate(self, env),
            _ => {}
        }
    }

    /// A view model's providers end (their destructors, when the view model unloads).
    pub fn deactivate(&mut self, env: &mut FeEnv, provider: &str, _view_model: &str) {
        match provider {
            "pausemenu" => pause::deactivate(self, env),
            "equipment" => equipment::deactivate(self),
            "equipmentloading" => loading::destroy(env),
            "postracemenu" => postrace::deactivate(self),
            "settings" => settings::deactivate(self),
            "tutorialpausemenu" => tutorial_pause::deactivate(self),
            "tutorial" => self.tutorial_ui = false,
            "badges" => badges::deactivate(self),
            "activityfeedfriend" => ridernet::friends::deactivate(self, env),
            "wallmenu" => wallmenu::deactivate(self, env),
            "music" => music::deactivate(self, env),
            "onlinepass" => onlinepass::destroy(self),
            // the money-pack fields' provider gone (round rnstore1)
            "gameactions" => crate::game::economy::moneypack::destroy(self),
            // the custom-event list's input lock given back (0x825E7618)
            "globe" => globe::destroy(self, env),
            "customevent" => globe::custom_event::destroy(self),
            // screens revived by a package (modscreens1)
            "quicktrack" => quicktrack::deactivate(self),
            "awards" => awards::deactivate(self),
            // the provider destroyed with its last view model: no update takes a queued notification until a load
            // constructs one again (`notify::update`)
            "notification" => self.notifications.live = false,
            "unlocks" => self.unlocks_hint_wait = false,
            // a card the results' `A_OnlineViewProfile` opened ends with the provider
            raceresults::PROVIDER => {
                ridernet::friend_card::abandon_results(self, env);
                raceresults::destroy(self);
            }
            "avakeyboard" => ava::keyboard::deactivate(self),
            "avahub" => ava::hub::deactivate(self),
            // maps (M8b)
            "avamaps" => ava::maps::deactivate(self),
            "avaevents" => ava::events::deactivate(self, env),
            ridernet::event_join::PROVIDER => ridernet::event_join::deactivate(self),
            ridernet::event_share::PROVIDER => self.event_share.up = false,
            "avamodmenu" => ava::mods::deactivate(self, env),
            ava::hud_layout::PROVIDER => ava::hud_layout::deactivate(self),
            #[cfg(feature = "net")]
            "avaserverbrowser" => ava::browser::deactivate(self),
            #[cfg(feature = "net")]
            "avaplayers" => ava::session::players::deactivate(self),
            #[cfg(feature = "net")]
            "avachat" => ava::session::chat::deactivate(self),
            #[cfg(feature = "net")]
            "avastandings" => ava::session::standings::activate(self, false),
            #[cfg(feature = "net")]
            "avaquickchat" => ava::session::chat::quick_deactivate(self),
            _ => {}
        }
    }

    /// An action to a provider's listener: a movie's `Action(name, param)` resolved to its game action, or one the game
    /// posted, each to the provider that registered it (`crate::game::store::DataStore::action_provider`,
    /// `game_action`).
    pub fn action(&mut self, env: &mut FeEnv, provider: &str, action: &str, param: &ActionParam) {
        self.note(format!("action {action} ({provider}, {})", param.number));
        match provider {
            "bootflow" => boot::action(self, env, action, param.number),
            "menuhub" if action == menu::SPONSORED_EVENT => menu::select_sponsored(self, env, param.number),
            "menuhub" => menu::action(self, env, action),
            "equipment" => equipment::action(self, env, action, param),
            "activityfeed" => user::feed_action(self, env, action),
            "pausemenu" => pause::action(self, env, action),
            "hud" => hud_provider::action(self, env, action, param),
            "postracemenu" => postrace::action(self, env, action),
            "settings" => settings::action(self, env, action, param),
            "unlocks" => unlocks::action(self, env, action),
            "notification" => notify::action(self, env, action, param),
            "tutorial" => hint::tutorial_action(self, env, action, param),
            "tutorialpausemenu" => tutorial_pause::action(self, env, action, param),
            "badges" => badges::action(self, action, param),
            "activityfeedfriend" => ridernet::friends::action(self, env, action, param),
            // and the refresh its constructor registers (0x825A85A0 → 0x82F9E6B8)
            "wallmenu" => wallmenu::action(self, env, action),
            "music" => music::action(self, env, action, param),
            // screens revived by a package (modscreens1)
            "quicktrack" => quicktrack::action(self, env, action, param.number),
            "awards" => awards::action(self, env, action),
            "errorscreen" => errorscreen::action(self, env, action),
            "onlinepass" => onlinepass::action(self, action),
            // `globe.dd`'s actions and the info change its constructor 0x825EAE80 registers (its handler 0x825EBEB8)
            "globe" => globe::custom_list::action(self, env, action, param),
            // the create's result its constructor 0x82608628 registers (its handler 0x82606F28)
            "customevent" => globe::custom_event::action(self, env, action, param),
            "avakeyboard" => ava::keyboard::action(self, env, action, param),
            "avahub" => ava::hub::action(self, env, action, param.number),
            "avamainmenu" => ava::hub::main_menu_action(self, env, action),
            "avaoptions" => ava::options::action(self, env, action, param),
            // maps (M8b)
            "avamaps" => ava::maps::action(self, env, action, param),
            "avaevents" => ava::events::action(self, env, action, param),
            ridernet::event_join::PROVIDER => ridernet::event_join::action(self, env, action),
            ridernet::event_share::PROVIDER => ridernet::event_share::action(self, env, action),
            "avamodmenu" => ava::mods::action(self, env, action, param),
            ava::hud_layout::PROVIDER => ava::hud_layout::action(self, env, action, param),
            "avamodspause" => pause::mods(self, env, action),
            // the photo camera (modcam1)
            "avaphotopause" => ava::photo::action(self, env, action),
            ava::spectate::PROVIDER => ava::spectate::action(self, env, action),
            #[cfg(feature = "net")]
            "avaserverbrowser" => ava::browser::action(self, env, action, param),
            #[cfg(feature = "net")]
            "avapausemenu" => ava::session::pause::action(self, env, action),
            #[cfg(feature = "net")]
            "avaplayers" => ava::session::players::action(self, env, action, param),
            #[cfg(feature = "net")]
            "avaquickchat" => ava::session::chat::quick_action(self, env, action, param),
            // the argument as an integer (0x825F2D78: `(int)` of the action's number)
            "gameactions" if action == "A_AudioPlaySFX" => self.play_sound(param.number as i32),
            "gameactions" if action == "A_GameQuit" => flow::game_quit(self, env),
            // 0x825F2DE0…0x825F2DFC: the FE manager's +0x3C (name pointer 0x8380963C)
            "gameactions" if action == "A_GameRestart" => pause::game_restart(self, env),
            // 0x825F3134…0x825F31DC (name pointer 0x83809780), raised by the online notice's post 0xC7F19472
            "gameactions" if action == "A_LiveEventOnlineDisconnected" => {
                crate::game::liveevents::disconnect::online_disconnected(self, env);
            }
            // 0x825F31E4: `FERequestMoneyMessage` 0xB51717C5 (round rnstore1; Explore's drop screen's RB)
            "gameactions" if action == "A_EconomyRequestMoney" => crate::game::economy::moneypack::request(self, env),
            "gameactions" if action == "A_GameQuitComplete" => flow::game_quit_complete(self, env),
            // 3.02's provider TU2 0x825C06B8 (TU2 0x825C0BF0…0x825C0C14: the hash of the name, set by TU2 0x8370E960):
            // message 0x7BB4A1D7 to the live-event manager's ready-up toggle; the disc's provider has no such action
            "gameactions" if action == "A_GameHeadToHeadReadyUpToggle" => {
                self.live_calls.push(crate::game::liveevents::front::Call::ReadyUpToggle);
            }
            // 0x825F2D78: `GoToScreen(0x37)`, the HUD
            "gameactions" if action == "A_GameGameplayStarted" => self.go_to_screen(env, screens::id::HUD),
            // the FE manager's view event for the player's pad lost (0x82407758, [`pads::connection`]): the nav event
            // `globalpopup_open_controllerpull` (0x825F2D78), which no state of `ssxgame.nav` takes
            "gameactions" if action == "ControllerPull" => {
                self.note("nav event globalpopup_open_controllerpull (no transition of ssxgame.nav takes it)");
                env.nav_events.push("globalpopup_open_controllerpull".into());
            }
            // the Explore results' Y ("RiderNet Favorite", `upvote`): the like (0x825CBFE8 → the FE manager's +0xCC)
            "raceresults" if action == "A_TrackUpvote" => recommend::track_upvote(self, env),
            // a network session's round: its results stay up until the server's next round (the host takes the
            // level on, the post-race menu's restart or quit its way); its A opens the Players screen over them
            #[cfg(feature = "net")]
            "raceresults" if action == "A_GameAdvanceScreen" && self.ava.session.rounds.is_some() => {
                ava::session::players::open_over_results(self, env);
            }
            "raceresults" if action == "A_GameAdvanceScreen" => {
                let success = self.last_success.unwrap_or(false);
                flow::results_advance(self, env, success)
            }
            // the live event results' menu (0x825C8828's rows; 0x825CBFE8)
            "raceresults" if matches!(action, "A_GameRestartStage" | "A_GameQuitStage" | "A_GameAdvanceFlow") => {
                crate::game::liveevents::results_screen::action(self, env, action)
            }
            // the drop selector's medal animation ends → 0x825ED350: `GLOBE_ProgressionAnimComplete` (0xBF), the
            // queue's wait
            "gamemodes" if action == "A_TrackProgressionAnimComplete" => {
                env.values.set_bool(progression::ANIM_COMPLETE, true);
            }
            _ => {}
        }
    }

    /// A movie's `DataAction(data, action, params)` → the provider's data-action handler.
    pub fn data_action(&mut self, env: &mut FeEnv, provider: &str, dp: &str, action: &str, param: &ActionParam) {
        self.note(format!("data action {action} on {dp} ({provider})"));
        match (provider, action) {
            ("settings", _) => settings::data_action(self, env, dp, action, param),
            ("music", _) => music::data_action(self, env, dp, action, param),
            ("avaoptions", _) => ava::options::data_action(self, env, dp, action, param),
            #[cfg(feature = "net")]
            ("avabrowserfilters", _) => ava::browser::filters::data_action(self, env, dp, action, param),
            // `wallmenu.dd`: the actions of `dp_wall_menu_data`
            ("wallmenu", _) => wallmenu::data_action(self, env, action),
            // `customevent.dd`: the controls' toggles, the advance and back (the data-action handler 0x82607400)
            ("customevent", _) => globe::custom_event::data_action(self, env, dp, action, param),
            // `raceresults.dd`'s `race_results_gamertag`: the rival rows' callout (0x825CBE70)
            (raceresults::PROVIDER, "A_RaceResultsGetCallout") => raceresults::get_callout(self, env, param),
            (raceresults::PROVIDER, "A_OnlineViewProfile") => raceresults::view_profile(self, env, param),
            ("globe", "A_GameAdvanceScreen") => globe::advance(self, env),
            ("globe", "A_GamePreviousScreen") => globe::previous(self, env),
            // the TU's drop screen's Freeride button (`exploredrop.gfx`; `globe.dd`'s `freeride` action)
            ("globe", "A_GameFreeride") => globe::freeride(self, env),
            // `globe.dd`'s `viewprofile` on `dp_profile_callout` (0x825EB2E0)
            ("globe", "A_OnlineViewProfile") => globe::view_profile(self, env),
            ("equipmentloading", "A_EquipmentLoadingBackgroundLoaded") => flow::loading_screen_loaded(self),
            ("equipmentloading", _) => {}
            _ => {}
        }
    }

    /// The nav's C++ actions the front-end providers register (`nav:addAction`).
    pub fn nav_action(&mut self, env: &mut FeEnv, name: &str, args: &[String]) -> bool {
        let arg = args.first().map(String::as_str).unwrap_or("");
        match name {
            "set_dimmer_state" | "push_dimmer_state" | "pop_dimmer_state" => self.dimmer.nav(name, arg),
            "show_selected_drop_info" | "hide_selected_drop_info" => {
                self.user.drop_info_shown = name == "show_selected_drop_info";
                self.publish.push("dp_drop_data".into());
            }
            // `doQuit` (0x825F1FC0) posts the same message as `doContinue` (0x825F2020)
            "doContinue" | "doQuit" => flow::do_continue(self, env),
            "doRestart" => pause::do_restart(self, env),
            "do_skip_race" => flow::do_skip_race(self, env),
            // the repost dialog's answers (registered by the `raceresults` constructor, 0x825CBBC0…0x825CBC24)
            raceresults::CONFIRM_ACTION => raceresults::confirm(self),
            raceresults::FORFEIT_ACTION => raceresults::forfeit(self),
            "do_event_quit" | "do_event_restart" | "do_restart_never_show_again" | "do_close_popup" => {
                pause::nav_action(self, env, name);
            }
            // the `nisprompt` provider's (registered by its constructor 0x825D7CA8)
            "do_event_equipment_quit_yes" => crate::game::hud::nis::equipment_quit_yes(self, env),
            "do_event_equipment_quit_no" => crate::game::hud::nis::equipment_quit_no(self, env),
            "do_exit_settings_without_save"
            | "do_reset_gameplay_settings"
            | "do_reset_audio_settings"
            | "do_reset_tutorial_messages" => {
                settings::nav_action(self, env, name);
            }
            "sell_confirm" | "advance_to_game" | "advance_to_game_confirmed" | "never_show_low_survive_again" => {
                equipment::nav_action(self, env, name);
            }
            "evaluatePrevious" => flow::evaluate_previous(self, env, args),
            // the disconnect popups' close (`gameactions`, registered by its constructor at 0x825F3B20)
            "setQuitToMainMenu" => flow::set_quit_to_main_menu(self, env, args),
            // the flow manager's (0x8259EDA4…: on `go_to_globalrange` / `go_to_explorerange`)
            "init_liveevents_mode" => globe::live::init_liveevents_mode(self, env),
            "init_explore_mode" => globe::live::init_explore_mode(self, env),
            "do_reset_music_selection" => music::do_reset(self),
            // screens revived by a package (modscreens1): the QuickTrack provider's (registered by its constructor
            // 0x825CD428)
            "populateQuickTracks" => quicktrack::populate_tracks(self),
            "populateQuickBoarders" => quicktrack::populate_boarders(self, env),
            "populateQuickBoards" => quicktrack::populate_boards(self, env),
            ava::hub::EXIT_ACTION => ava::hub::exit(self),
            // signing in to RiderNet from the game (rnglue1)
            n if n.starts_with("do_ava_friends_") => ridernet::friends::nav_action(self, env, n),
            ava::ridernet::SIGN_IN_ACTION
            | ava::ridernet::CANCEL_ACTION
            | ava::ridernet::CLOSED_ACTION
            | ava::ridernet::ACCOUNT_ACTION => {
                ava::ridernet::nav_action(self, env, name);
            }
            // the console's reconnect route (screen 0x45; the flow manager's actions, 0x8259EC68)
            reconnect::DO_FE_SIGNIN | reconnect::DO_RECONNECT_SUCCESS | reconnect::DO_RECONNECT_CANCEL => {
                reconnect::nav_action(self, env, name);
            }
            // the friends provider's action while it exists (0x82619BBC: 0x82618F18)
            ridernet::friends::NETWORK_DISCONNECT_ACTION if self.friend_screen.active => {
                ridernet::friends::network_disconnect(self, env);
            }
            // maps (M8b)
            ava::maps::MESSAGE_OK => ava::maps::nav_action(self),
            // the join entry's question and its messages (rnjoin1)
            "do_ava_join_yes" | "do_ava_join_no" | "do_ava_join_ok" => {
                ridernet::event_entry::front::nav_action(self, env, name);
            }
            ava::spectate::CONFIRM_YES => ava::spectate::choose(self, env),
            level_lost::MESSAGE_OK => level_lost::message_ok(self, env),
            ava::mods::CONFIRM_YES | ava::mods::CONFIRM_NO | ava::mods::MESSAGE_OK => {
                ava::mods::nav_action(self, name);
            }
            "do_ava_options_discard" | "do_ava_options_reset" | "do_ava_settings_replace" | "do_ava_settings_keep" => {
                ava::options::nav_action(self, env, name);
            }
            #[cfg(feature = "net")]
            "do_ava_connect_cancel" | "do_ava_browser_message_ok" | "do_ava_link_yes" | "do_ava_link_no" => {
                ava::browser::connect::nav_action(self, env, name);
            }
            #[cfg(feature = "net")]
            "do_ava_browser_filters_discard" | "do_ava_browser_filters_reset" => {
                ava::browser::filters::nav_action(self, env, name);
            }
            "enterFE" | "enterGameplay" | "activityfeedwelcomestart" | "setGlobeInputEnabled" | "enter_online_mode" => {
                flow::misc_nav(self, env, name, arg)
            }
            // 0x825EF570 / 0x825EF618: with `POPUP_disable_input` (0x1C0) set — the FE manager's save holds it from its
            // request to its end (0x82405FB0 / 0x82405F50) — the FE manager's vtable +0xD8 takes one input lock off
            // (the dialog answerable) and +0xDC puts it back; the dialog's handler 0x8244E8B0 does not write it
            "saveload_popup_open" | "saveload_popup_close" => {
                if env.values.bool(savemgr::POPUP_DISABLE_INPUT) {
                    self.input_lock += if name == "saveload_popup_open" { -1 } else { 1 };
                }
            }
            _ => return false,
        }
        true
    }
}
