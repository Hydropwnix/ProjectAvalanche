use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::pause::POPUP_IS_ACTIVE;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::loc::Localization;

pub const PLAYERS: &str = "A_AvaPausePlayers";
pub const LEAVE: &str = "A_AvaPauseLeave";
pub const LEAVE_POPUP: &str = "ava_leave_server";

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
