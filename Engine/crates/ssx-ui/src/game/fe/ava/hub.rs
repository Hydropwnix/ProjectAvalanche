use ssx_config::port_options::MenuFocus;

use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::menu::{self, MenuItem};
use crate::game::fe::{FeEnv, FrontEnd, pause::GameRequest, screens};
use crate::game::loc::Localization;
use crate::game::values::UiValues;

pub const DP_MENU: &str = "dp_ava_hub_menu";
pub const DP_INDEX: &str = "dp_ava_hub_menu_index";
pub const OPEN: &str = "go_to_ava_hub";
pub const MAIN_MENU_BACK: &str = "A_AvaMainMenuBack";
pub const EXIT_POPUP: &str = "ava_exit";
pub const EXIT_ACTION: &str = "do_ava_exit";
/// The hub's Exit item (and its back): the quit popup.
pub const EXIT_ITEM: &str = "A_AvaExit";
pub const GLOBAL_EVENTS: &str = "A_AvaGlobalEvents";
pub const RIDER_NET: &str = "A_AvaRiderNet";
const HIGHLIGHT: &str = "A_AvaHubHighlight";
const GLOBAL_EVENTS_MODE: i64 = 3;

#[derive(Clone, Debug, Default)]
pub struct Hub {
    pub on: bool,
    pub active: bool,
    pub items: Vec<MenuItem>,
    pub index: i32,
    pub last: Option<&'static str>,
}

pub fn activate(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.set_game_mode(env, -1);
    fe.set_screen(screens::id::MAIN_MENU);
    // PORT(choice): the menu writes the main menu's four flow flags at its activation as 0x825DCFB0 does (0xA6 and 0xA1
    // set, 0xA2 / 0xA3 = `chapter_2_drop_gen_1` completed), because it takes the main menu's place at screen 2 and
    // the dock's SELECT (`ProcessClientInput`'s `open_activity_feed`) opens RiderNet from it. A console sign-in without
    // earnings ended on the main menu (`GoToScreen(2)`, 0x82395F50), whose activation set them before any other screen
    // read them: the in-ride dock takes badges and geotags only with 0xA6 (`hud.vm`'s `mcInGameNotification`), a
    // friend's custom event starts only with 0xA3 (0x8246A920) and an Explore challenge only with 0xA2. (A sign-in with
    // earnings ends on the welcome hub, screen 5, which writes none of them, on the console as in the port.)
    menu::write_flow_flags(fe, env);
    let title = env.loc.text("TXT_AVA_HUB_TITLE");
    env.values.set_str(0x32, title);
    env.values.set_str(0x33, "");
    menu::write_progress(fe, env);
    env.values.set_int(crate::game::signin::reconnect::RECONNECTING_MODE, 0);
    fe.ava.hub.items = items(fe, env.values, env.loc);
    // PORT(choice): the port's menu follows the game's menus' option; the original has no such menu.
    let last = match fe.menu_focus {
        MenuFocus::FirstItem => None,
        MenuFocus::LastItem => {
            fe.ava.hub.last.and_then(|a| fe.ava.hub.items.iter().position(|it| it.advance == a && it.enabled))
        }
    };
    fe.ava.hub.index = last.and_then(|i| i32::try_from(i).ok()).unwrap_or(0);
    fe.ava.hub.active = true;
    fe.publish.extend([DP_MENU.into(), DP_INDEX.into()]);
    env.nav_events.push("backgroundcontainer_disable".into());
}

fn items(fe: &FrontEnd, values: &UiValues, loc: &mut Localization) -> Vec<MenuItem> {
    let item = |loc: &mut Localization, key: &str, enabled: bool, advance| MenuItem {
        item: loc.text(key),
        desc: String::new(),
        enabled,
        focusable: enabled,
        advance,
        highlight: HIGHLIGHT,
        rider_net: false,
        // PORT(choice): back on the hub asks whether to quit, as its Exit item does (with the packages' menus only:
        // without, back does nothing there); the console had no such menu.
        back: if ssx_core::rider_showcase::enabled() { EXIT_ITEM } else { "" },
    };
    // PORT(choice): the menu lists Singleplayer, Global Events, RiderNet, Server Browser, Maps, Options, Credits, Exit
    // (the user's decisions of 2026-12-27: Global Events and RiderNet out of Singleplayer as items of their own,
    // Multiplayer named Server Browser). Global Events is the main menu's row (`TXT_M_GLOBE_LIVE_EVENTS`, open while
    // 0xA3 is set and 0x1B4 clear), RiderNet the main menu's row by the port's name for it (`TXT_AVA_HUB_RIDERNET`; the
    // main menu's row is the RiderNet logo cell with an empty title; enabled while 0x1B4 is clear, focusable always);
    // a package that hides the menu `main`'s `global_events` or `ridernet` hides them here. Singleplayer is greyed
    // while the main menu would list no open row (a package hiding World Tour, Explore locked or hidden), so it never
    // opens an empty menu. The port's nav overlay (`nav/overlay.json`) gives `AvaHub` the main menu's transitions for
    // what the two rows raise (the offline gate's popup `fe_online_user_required_gate` and its OK, `go_to_fereconnect`,
    // `go_to_global_wall_menu`, the port's RiderNet sign-in popups `ava_ridernet_*`). The console had no such menu: its
    // main menu (0x825DC168) listed World Tour, Explore, Global Events and RiderNet.
    let mut items = vec![item(loc, "TXT_AVA_HUB_SINGLEPLAYER", menu::lists_open_mode(fe, values), "A_AvaSingleplayer")];
    if fe.shown("main", "global_events") {
        let row = menu::live_events_item(values, loc, "");
        items.push(MenuItem { desc: String::new(), advance: GLOBAL_EVENTS, highlight: HIGHLIGHT, ..row });
    }
    if fe.shown("main", "ridernet") {
        let row = menu::rider_net_item(values, loc, "");
        let title = loc.text("TXT_AVA_HUB_RIDERNET");
        items.push(MenuItem {
            item: title,
            desc: String::new(),
            advance: RIDER_NET,
            highlight: HIGHLIGHT,
            rider_net: false,
            ..row
        });
    }
    items.extend([
        item(loc, "TXT_AVA_HUB_MULTIPLAYER", cfg!(feature = "net"), "A_AvaMultiplayer"),
        item(loc, "TXT_AVA_HUB_MAPS", true, "A_AvaMaps"),
        item(loc, "TXT_AVA_HUB_OPTIONS", true, "A_AvaOptions"),
        item(loc, "TXT_AVA_HUB_CREDITS", true, "A_AvaCredits"),
        item(loc, "TXT_AVA_HUB_EXIT", true, "A_AvaExit"),
    ]);
    items
}

pub fn deactivate(fe: &mut FrontEnd) {
    fe.ava.hub.active = false;
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: f64) {
    if let Some(it) = fe.ava.hub.items.iter().find(|it| it.advance == action) {
        fe.ava.hub.last = Some(it.advance);
    }
    match action {
        "A_AvaSingleplayer" => env.nav_events.push("go_to_menu".into()),
        GLOBAL_EVENTS => menu::action(fe, env, "A_MenuLiveEvents"),
        RIDER_NET => menu::action(fe, env, "A_MenuRiderNet"),
        #[cfg(feature = "net")]
        "A_AvaMultiplayer" => {
            fe.ava.browser.enter_fresh();
            env.nav_events.push(crate::game::fe::ava::browser::OPEN.into());
        }
        "A_AvaMaps" => env.nav_events.push(crate::game::fe::ava::maps::OPEN.into()),
        "A_AvaOptions" => crate::game::fe::ava::options::open(fe, env),
        "A_AvaCredits" => env.nav_events.push("go_to_ava_credits".into()),
        EXIT_ITEM => env.nav_events.push(EXIT_POPUP.into()),
        "A_AvaHubHighlight" => {
            fe.ava.hub.index = param as i32;
            fe.note(format!("hub: item {param} highlighted"));
        }
        _ => {}
    }
}

// PORT(choice): with the port's layer every way from the Global Events (game mode 3) back to the main menu opens the
// Project Avalanche menu, whose item they are: B on their wall (`GlobalWallMenu`'s `evaluatePrevious(go_to_menu)`), B
// on their globe's range when the wall is bypassed (`A_GamePreviousScreen` 0x825EC908 sets
// `WALL_DestScreenIfBypassingWall` 0x232 = 2, `previous` opens the wall, whose constructor 0x825A85A0 with no entry or
// offline goes to screen 0x232), the disconnect popups' close (`globalevent_disconnect_close_popup` in `GlobalEvents`,
// `CustomGlobalEventFlow`, `Equipment`), `Gameplay`'s `previous` on a screen outside 0x30 / 0x1E / 0x22…0x26 / 0x28 /
// 0x37 / 0x40 (index 0, `go_to_menu`), and the reconnect screen's cancel with `ONLINE_RECONNECTING_MODE` 3
// (`do_reconnect_cancel` 0x82598710). The nav overlay (`nav/overlay.json`) takes the ways the disc's chart goes by
// itself: the offline and privilege gates' OK (`fe_online_user_requred_ok`, `fe_online_privilege_required_ok`) on
// `GlobalWallMenu`, `GlobalRange`, `GlobalPeak` and `GlobalDrop` to `AvaHub` with the disc's `popPopup` and
// `setBackoutToMainMenu` (where `GlobalEvents` takes them to `MainMenu`), and the reconnect screen's `go_to_ava_hub`
// with `setBackoutToMainMenu(Reconnect)` as its `go_to_menu`. The console went to its main menu (`GoToScreen(2)`,
// `go_to_menu`), which listed them.
pub fn back_from_mode(fe: &mut FrontEnd, env: &mut FeEnv, mode: i64) -> bool {
    if !fe.ava.hub.on || mode != GLOBAL_EVENTS_MODE {
        return false;
    }
    fe.note("hub: the Global Events' way back to the main menu → the Project Avalanche menu");
    fe.go_to_screen_by(env, screens::id::MAIN_MENU, OPEN);
    true
}

pub fn main_menu_action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    if action == MAIN_MENU_BACK {
        fe.note("hub: the main menu's back");
        fe.menu.active = false;
        env.nav_events.push(OPEN.into());
    }
}

pub fn exit(fe: &mut FrontEnd) {
    fe.note("hub: exit asked");
    fe.requests.push(GameRequest::ExitGame);
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, dp: &str) -> Option<Value> {
    match dp {
        DP_MENU => Some(menu::items_value(cx, &fe.ava.hub.items)),
        DP_INDEX => Some(Value::Number(f64::from(fe.ava.hub.index))),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
