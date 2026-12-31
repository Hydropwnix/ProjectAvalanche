//! A session's pause menu (`dp_pause_menu_data` of the game's `pausemenu` view, with the port's provider `avapausemenu`
//! added to its view model): Resume, Players, Settings (the game's own pause settings), Leave server. The game's
//! restart, objective and quit are not offered: the drop, its event and the riders are the server's (the drop's
//! objective is not what the server's instance plays). Leave server asks first with a popup of the game's kind
//! (`ava_leave_server`, No by default) and then leaves the level as the game's quit does (`do_event_quit`: the save the
//! session skips, the quit stage), which ends the session (the goodbye, "you left the server"). The ride steps on under
//! every screen of this menu (`multiplayer.md` §6.4).
// Docs/research/ui.md §27.1

use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::pause::POPUP_IS_ACTIVE;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::loc::Localization;

/// The provider's actions (`viewmodels/datadefinitions/avapausemenu.dd`).
pub const PLAYERS: &str = "A_AvaPausePlayers";
pub const LEAVE: &str = "A_AvaPauseLeave";
/// The Leave popup's nav event.
pub const LEAVE_POPUP: &str = "ava_leave_server";

/// The session's items: Resume, Players, Settings, (with a package that has a menu) Mods, Leave server (each its text
/// key and its `eventAdvance`).
// PORT(choice): with a package that has a menu the session's pause menu lists Mods before Leave server, as the single
// player's lists it after Settings; the console's pause menu has no mods.
pub fn items(fe: &FrontEnd) -> Vec<(&'static str, &'static str)> {
    let mut items = vec![
        ("TXT_PAUSE_MENU_HEADING", "Resume"),
        ("TXT_AVA_PAUSE_PLAYERS", PLAYERS),
        ("TXT_PAUSE_MENU_SETTINGS", "A_GameSettings"),
    ];
    if crate::game::fe::pause::mods_item(fe) {
        items.push(("TXT_AVA_PAUSE_MODS", crate::game::fe::ava::mods::PAUSE_ACTION));
    }
    if let Some(key) = crate::game::fe::ava::spectate::item(fe) {
        items.push((key, crate::game::fe::ava::spectate::PAUSE_ACTION));
    }
    items.push(("TXT_AVA_PAUSE_LEAVE", LEAVE));
    items
}

/// `dp_pause_menu_data`: [`items`], all enabled.
pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization) -> Value {
    let mut out = Vec::new();
    for (key, advance) in items(fe) {
        let o = Value::Object(cx.new_object());
        let _ = cx.set_member(&o, "strItem", Value::str(&loc.text(key)));
        let _ = cx.set_member(&o, "bEnabled", Value::Bool(true));
        let _ = cx.set_member(&o, "bFocusable", Value::Bool(false));
        let _ = cx.set_member(&o, "eventAdvance", Value::str(advance));
        out.push(o);
    }
    Value::Object(cx.new_array(out))
}

/// The provider's actions: the Players screen (the pause holds, as for the game's settings), the Leave popup.
pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    if !fe.network_session {
        return;
    }
    match action {
        PLAYERS => {
            fe.pause.last = Some(PLAYERS);
            fe.pause.players = true;
            fe.note("pause menu: the Players screen");
            env.nav_events.push(super::players::OPEN.into());
        }
        LEAVE => {
            fe.pause.last = Some(LEAVE);
            env.values.set_bool(POPUP_IS_ACTIVE, true);
            let name = crate::game::fe::ava::bounded(
                &fe.ava.session.server,
                ssx_net_proto::name::MAX_SERVER_NAME_CHARS,
                fe.ava.glyphs.as_ref(),
            );
            let body = env.loc.format("TXT_AVA_LEAVE_BODY", &[&name]);
            env.values.set_str(crate::game::fe::popup::POPUP_BODY, body);
            env.nav_events.push(LEAVE_POPUP.into());
        }
        _ => {}
    }
}
