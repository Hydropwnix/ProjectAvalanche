use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::friends::screen::{Record, STATE_FRIEND, STATE_PENDING, STATE_POTENTIAL};
use crate::game::loc::Localization;
use crate::game::value_names::ui_key;

const USER_ONLINESTATUS: u16 = ui_key("USER_onlinestatus");

pub use super::friend_card::{PortRow, nav_action, update_card};

mod challenges;
#[cfg(test)]
mod tests;

pub const DP_ITEMS: &str = "dp_friends_items";
pub const DP_DETAILS: &str = "dp_friends_item_details";
pub const DP_INDEX: &str = "dp_friends_item_index";
pub const DP_CHALLENGES: &str = "dp_friends_challenges";
pub const DP_HEADING: &str = "dp_friends_challenge_heading";
pub const DP_CHALLENGE_INDEX: &str = "dp_friends_challenge_index";
pub const DP_ONLINE: &str = "dp_friends_online_status";
pub const DP_LOCKED: &str = "dp_friends_locked_status";

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Text(String),
    Number(i32),
}

#[derive(Clone, Debug, Default)]
pub struct FriendScreen {
    pub active: bool,
    pub selected: i32,
    pub max: i32,
    pub unselectable: i32,
    pub start: i32,
    pub index: i32,
    pub challenge_max: i32,
    pub challenge_unselectable: i32,
    pub challenge_start: i32,
    pub challenge_index: i32,
    pub challenge_selected: i32,
    pub challenges: Vec<crate::game::challenges::entries::Entry>,
    pub challenges_dirty: bool,
    pub locked: bool,
    pub save_mode: i32,
    pub details: Vec<(&'static str, Field)>,
    pub port_rows: Vec<PortRow>,
    pub card: super::friend_card::Card,
    pub disconnect: Disconnect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Disconnect {
    #[default]
    None,
    Raised,
    Continued,
}

pub fn live(fe: &FrontEnd) -> bool {
    fe.friend_screen.active || fe.friends.signed_in() || fe.friends.lists.friends.is_some()
}

pub fn activate(fe: &mut FrontEnd, env: &mut FeEnv, view_model: &str) {
    fe.event_join.page = super::event_join::Page::of(view_model);
    if !live(fe) {
        return;
    }
    fe.friend_screen.active = true;
    fe.friends.controller = i64::from(env.values.int(crate::game::fe::pads::USER_CONTROLLER_ID));
    challenges::counted(fe, env.values, env.live_events.0, |friends, counts| {
        friends.build_records_with(Some(counts));
        true
    });
    fe.friend_screen.locked = !crate::game::fe::menus::settings::scheme_unlocked(fe);
    fe.friend_screen.selected = 0;
    super::friend_card::rows_activated(fe, env);
    fe.note(format!(
        "friends: message 0x84486887 — {} records ({} friends, {} pending), {} port rows",
        fe.friends.records.len(),
        fe.friends.lists.friends.as_ref().map_or(0, |l| l.len()),
        fe.friends.lists.pending.as_ref().map_or(0, |l| l.len()),
        fe.friend_screen.port_rows.len()
    ));
    fe.publish.extend([DP_ONLINE, DP_LOCKED, DP_ITEMS, DP_INDEX].map(String::from));
}

pub fn deactivate(fe: &mut FrontEnd, env: &mut FeEnv) {
    (fe.event_join.page, fe.event_join.event) = Default::default();
    if !fe.friend_screen.active {
        return;
    }
    super::friend_card::abandon(fe, env);
    fe.friends.clear_records();
    crate::game::fe::savemgr::owner_destroyed(fe, crate::game::fe::savemgr::Listener::Friends);
    fe.friend_screen = FriendScreen::default();
}

pub fn rows(fe: &FrontEnd, loc: &mut Localization) -> Vec<Record> {
    let mut rows = fe.friends.records.clone();
    rows.extend(fe.friend_screen.port_rows.iter().map(|r| r.record(fe, loc)));
    rows
}

fn row_at(fe: &FrontEnd, index: f64, loc: &mut Localization) -> Option<(usize, Record)> {
    let i = usize::try_from(fctidz_low(index).wrapping_add(fe.friend_screen.start)).ok()?;
    rows(fe, loc).into_iter().nth(i).map(|r| (i, r))
}

fn fctiwz(v: f64) -> i32 {
    if v.is_nan() { i32::MIN } else { v as i32 }
}

fn fctidz_low(v: f64) -> i32 {
    v as i64 as i32
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    if !fe.friend_screen.active {
        return;
    }
    let s = &mut fe.friend_screen;
    match action {
        "A_ActivityFeedFriendSetup" => {
            (s.max, s.unselectable) = (fctiwz(param.field("maxData")), fctiwz(param.field("unselectableData")));
            (s.start, s.index) = (0, 0);
        }
        "A_ActivityFeedFriendRequestData" => {
            let d = fctiwz(param.number);
            if d < 1 {
                if s.start >= 1 {
                    s.start = s.start.wrapping_add(d);
                } else {
                    s.index = s.index.wrapping_add(d);
                }
            } else if s.index < s.unselectable {
                s.index = s.index.wrapping_add(d);
            } else {
                s.start = s.start.wrapping_add(d);
            }
            fe.publish.extend([DP_ITEMS, DP_INDEX].map(String::from));
        }
        "A_ActivityFeedFriendHighlightItem" => {
            s.selected = fctiwz(param.number).wrapping_add(s.start);
            fe.publish.push(DP_DETAILS.into());
        }
        "A_ActivityFeedFriendSelectItem" => {
            if let Some((_, r)) = row_at(fe, param.number, env.loc).filter(|(_, r)| r.state == STATE_FRIEND) {
                challenges::build(fe, env, r.id);
                fe.publish.extend([DP_CHALLENGES, DP_HEADING].map(String::from));
            }
        }
        "A_ActivityFeedFriendHideShowItem" => {
            let at = row_at(fe, param.number, env.loc).map(|(i, _)| i);
            if at.is_some_and(|i| fe.friends.hide_show(i)) {
                fe.publish.extend([DP_ITEMS, DP_DETAILS].map(String::from));
            }
            fe.wall_refresh_message();
            crate::game::signin::feed::globe_repost(fe, env);
        }
        "A_ActivityFeedFriendAddFriendItem" => {
            if let Some((i, r)) = row_at(fe, param.number, env.loc) {
                super::friend_card::open(fe, env, i, &r);
            }
        }
        "A_ActivityFeedFriendViewProfile" => {
            if let Some((i, r)) = row_at(fe, param.number, env.loc) {
                super::friend_card::open(fe, env, i, &r);
            }
        }
        "A_ActivityFeedFriendBack" => {
            fe.play_sound(6);
            save(fe, env, 2);
        }
        "A_ActivityFeedProfileSave" => save(fe, env, 0),
        "A_ActivityFeedFriendChallengeSetup" => {
            s.challenge_max = fctiwz(param.field("maxData"));
            s.challenge_unselectable = fctiwz(param.field("unselectableData"));
            (s.challenge_start, s.challenge_index) = (0, 0);
        }
        "A_ActivityFeedFriendChallengeRequestData" => {
            let d = fctiwz(param.number);
            if d < 1 {
                if s.challenge_start > 0 {
                    s.challenge_start = s.challenge_start.wrapping_add(d);
                } else {
                    s.challenge_index = s.challenge_index.wrapping_add(d);
                }
            } else if s.challenge_unselectable <= s.challenge_index {
                s.challenge_start = s.challenge_start.wrapping_add(d);
            } else {
                s.challenge_index = s.challenge_index.wrapping_add(d);
            }
            fe.publish.extend([DP_CHALLENGES, DP_CHALLENGE_INDEX].map(String::from));
        }
        "A_ActivityFeedFriendChallengeBack" => {
            challenges::clear(fe);
            let s = &mut fe.friend_screen;
            (s.challenge_max, s.challenge_start) = (0, 0);
            fe.publish.extend([DP_ITEMS, DP_DETAILS].map(String::from));
        }
        "A_ActivityFeedFriendChallengeSelectItem" => challenges::select(fe, env, fctiwz(param.number)),
        _ => {}
    }
}

pub(super) fn save(fe: &mut FrontEnd, env: &mut FeEnv, mode: i32) {
    fe.friend_screen.save_mode = mode;
    fe.savemgr.listen(crate::game::fe::savemgr::Listener::Friends);
    crate::game::fe::savemgr::fe_manager_save(fe, env);
}

pub fn save_ended(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.friend_screen.save_mode != super::event_join::SAVE_MODE {
        fe.event_join.event = None;
    }
    let event = match fe.friend_screen.save_mode {
        0 => "close_activity_feed",
        1 => return challenges::start(fe, env),
        2 => "go_to_activity_feed_home",
        super::event_join::SAVE_MODE => return super::event_join::start(fe, env),
        _ => return,
    };
    fe.note(format!("friends: the save ended (0x826187F8): {event}"));
    env.nav_events.push(event.into());
}

pub fn build(fe: &mut FrontEnd, cx: &mut Ctx, loc: &mut Localization, dp: &str) -> Option<Value> {
    if !fe.friend_screen.active {
        return None;
    }
    match dp {
        DP_ITEMS => Some(items(fe, cx, loc)),
        DP_DETAILS | DP_HEADING => {
            if dp == DP_DETAILS {
                details(fe, loc);
            }
            let o = Value::Object(cx.new_object());
            for (k, v) in &fe.friend_screen.details {
                let v = match v {
                    Field::Text(t) => Value::str(t),
                    Field::Number(n) => Value::Number(f64::from(*n)),
                };
                let _ = cx.set_member(&o, k, v);
            }
            Some(o)
        }
        DP_INDEX => Some(Value::Number(f64::from(fe.friend_screen.index))),
        DP_CHALLENGE_INDEX => Some(Value::Number(f64::from(fe.friend_screen.challenge_index))),
        DP_CHALLENGES => Some(challenges::items(fe, cx)),
        DP_LOCKED => Some(Value::Bool(fe.friend_screen.locked)),
        _ => None,
    }
}

fn items(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization) -> Value {
    let rows = rows(fe, loc);
    let s = &fe.friend_screen;
    let mut out = Vec::new();
    for row in 0..s.max.max(0) {
        let Some(r) = usize::try_from(s.start.wrapping_add(row)).ok().and_then(|i| rows.get(i)) else { break };
        let o = Value::Object(cx.new_object());
        let n = |v: i32| Value::Number(f64::from(v));
        let mut fields = vec![
            ("strItem", Value::str(&r.name)),
            ("assetUrl", Value::str(&r.picture)),
            ("bFocusable", Value::Bool(true)),
            ("bEnabled", Value::Bool(true)),
            ("numChallenges", Value::Number(f64::from(r.challenges as u32) + f64::from(r.events as u32))),
            ("numNewChallenges", Value::Number(f64::from(r.new_challenges as u32) + f64::from(r.events as u32))),
            ("isHidden", Value::Bool(r.hidden)),
            ("friendState", n(r.state)),
            ("itemId", n(row)),
            ("eventAdvanceParam", n(row)),
            ("eventHighlight", Value::str("A_ActivityFeedFriendHighlightItem")),
            ("eventHighlightParam", n(row)),
            ("eventBack", Value::str("A_ActivityFeedFriendBack")),
            ("eventViewProfile", Value::str("A_ActivityFeedFriendViewProfile")),
            ("eventViewProfileParam", n(row)),
        ];
        match r.state {
            STATE_FRIEND => {
                fields.push(("eventAdvance", Value::str("A_ActivityFeedFriendSelectItem")));
                fields.push(("eventHideShow", Value::str("A_ActivityFeedFriendHideShowItem")));
            }
            STATE_POTENTIAL => fields.push(("eventAdvance", Value::str("A_ActivityFeedFriendAddFriendItem"))),
            // PORT(choice): with the port's layer a request's row (`friendState` 2: one received, and the port's row of
            // one the account sent) advances to its card: `eventAdvance` = `A_ActivityFeedFriendViewProfile`, the action
            // of the movie's gamer-card button (`DIGITAL_THREE`: the pad's Y, the keyboard's Y), so that A (the
            // keyboard's Space) answers a request (Accept, Decline) or withdraws one. The console's builder 0x82617338
            // gave a state-2 row no `eventAdvance`, so A on it only played the advance sound (`A_AudioPlaySFX` 2):
            // Xbox Live's guide answered the requests.
            STATE_PENDING if fe.ava.hub.on => {
                fields.push(("eventAdvance", Value::str("A_ActivityFeedFriendViewProfile")))
            }
            _ => {}
        }
        for (k, v) in fields {
            let _ = cx.set_member(&o, k, v);
        }
        out.push(o);
    }
    Value::Object(cx.new_array(out))
}

fn details(fe: &mut FrontEnd, loc: &mut Localization) {
    let rows = rows(fe, loc);
    let Some(r) = usize::try_from(fe.friend_screen.selected).ok().and_then(|i| rows.get(i)).cloned() else { return };
    let port = usize::try_from(fe.friend_screen.selected).is_ok_and(|i| i >= fe.friends.records.len());
    // PORT(choice): the port's rows (a sent request, "Add a friend") describe themselves with the port's texts and show
    // no online status: an empty `strOnline`, which the movie writes as it is into `mcFriendInfo`'s and
    // `mcWallHeader`'s `mcConnectivity` (0x2FD6, 0x3189; nothing else reads it). The page knows no status of a sent
    // request's player, and "Add a friend" is no player. The console had no such rows (its requests and its adding
    // were Xbox Live's guide).

    // PORT(choice): an online friend who is in a live event has "In a Global Event" in the online status's place; the
    // console's status said online or offline (TXT_INV_LOGGED_IN, TXT_ONLINE_STATUS_0) and no more.
    let in_event = !port && r.state == STATE_FRIEND && r.online && fe.friend_events.of(r.id).is_some();
    let online = match (port, r.online) {
        (true, _) => String::new(),
        (false, true) if in_event => loc.text("TXT_AVA_EVENTS_FRIEND_IN"),
        (false, true) => loc.text("TXT_INV_LOGGED_IN"),
        (false, false) => loc.text("TXT_ONLINE_STATUS_0"),
    };
    let layer = fe.ava.hub.on;
    let mut set = |k: &'static str, v: Field| match fe.friend_screen.details.iter_mut().find(|(n, _)| *n == k) {
        Some(slot) => slot.1 = v,
        None => fe.friend_screen.details.push((k, v)),
    };
    set("strItem", Field::Text(r.name.clone()));
    set("assetUrl", Field::Text(r.picture.clone()));
    set("strOnline", Field::Text(online));
    set("friendState", Field::Number(r.state));
    set("strExploreRivalry", Field::Text(loc.text("TXT_EXPLORE_RIVALRY_COLON")));
    set("strChallenges", Field::Text(loc.text("TXT_CHALLENGES")));
    set("strRecent", Field::Text(loc.text("TXT_RECENT")));
    set("strActiveGlobalEvents", Field::Text(loc.text("TXT_ACTIVE_GLOBAL_EVENTS_COLON")));
    set("numActiveGlobalEvents", Field::Number(r.events));
    set("numChallenges", Field::Number(r.challenges));
    set("numNewChallenges", Field::Number(r.new_challenges));
    if port {
        let key = if r.state == STATE_PENDING { "TXT_AVA_FRIENDS_SENT_DESC" } else { "TXT_AVA_FRIENDS_ADD_DESC" };
        set("description", Field::Text(loc.text(key)));
    } else if r.state == STATE_PENDING && layer {
        // PORT(choice): with the port's layer a received request's description names its sender and the button that
        // answers it (`TXT_AVA_FRIENDS_PENDING_DESC`: A opens its card, `items`): the movie hides the details' button
        // prompt (`mcFriendInfo.mcButtonPrompt`) for `friendState` 2 and shows the description in its place
        // (`ActivityFeedFriends` `Publish` 0x2E8D…0x2F40). The console's `TXT_FRIEND_REQUEST_PENDING` ("Friend
        // request pending.") named no button: Xbox Live's guide answered the request.
        set("description", Field::Text(loc.format("TXT_AVA_FRIENDS_PENDING_DESC", &[&r.name])));
    } else if r.state == STATE_PENDING {
        set("description", Field::Text(loc.text("TXT_FRIEND_REQUEST_PENDING")));
    } else if r.state == STATE_POTENTIAL {
        set("description", Field::Text(loc.format("TXT_ADD_FRIEND_OF_FRIEND", &[&r.name, &r.via])));
    }
    set("strFriendHeading", Field::Text(loc.text("TXT_RIVALS_LOWER")));
}

pub const NETWORK_DISCONNECT_ACTION: &str = "do_activityfeed_networkdisconnect";
const NETWORK_DISCONNECT_POPUP: &str = "go_to_activityfeed_networkdisconnect_popup";
pub const NETWORK_DISCONNECT_POPUP_NAME: &str = "activityfeed_networkdisconnect";

pub fn network_disconnect(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.note("friends: do_activityfeed_networkdisconnect (0x82618ED0): the save, then close_activity_feed");
    fe.friend_screen.disconnect = Disconnect::Continued;
    save(fe, env, 0);
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    if !fe.friend_screen.active {
        fe.friends.records_dirty = false;
        return;
    }
    let popup_up = fe.popups.stack.iter().any(|p| p == NETWORK_DISCONNECT_POPUP_NAME);
    if fe.friend_screen.disconnect == Disconnect::Raised && env.nav_idle && !popup_up {
        fe.friend_screen.disconnect = Disconnect::None;
    }
    if env.values.is_dirty(USER_ONLINESTATUS) {
        fe.publish.push(DP_ONLINE.into());
        if env.values.int(USER_ONLINESTATUS) != 0 {
            fe.publish.push(DP_ITEMS.into());
        } else if fe.game_mode != 3 {
            disconnect_popup(fe, env);
        }
    }
    if std::mem::take(&mut fe.friends.records_dirty) {
        fe.publish.extend([DP_ITEMS, DP_DETAILS].map(String::from));
    }
    challenges::update(fe, env);
}

// PORT(choice): the popup is raised once while one raised on this screen waits for its Continue or that Continue has
// been taken (the save, then `close_activity_feed`); it is raised again once it left the popup stack another way. The
// console's update 0x8261B558 raised it on every update that saw UI 0x22F written at 0 (its dirty bit, 0x8261B584),
// whatever the popup stack held, and the stack keeps each push (0x82F96A58); `popPopup` takes the top one whatever its
// name (0x82F968C0), and `networkdisconnect_continue` has a transition only in `ActivityFeedFriends`, so a second popup
// raised before the first one's Continue closed the feed was left over a nav state with no transition for its button,
// and the provider's destructor 0x8261A0A8 had taken `do_activityfeed_networkdisconnect` off: nothing took its
// Continue and the player was stuck. A second write of 0x22F at 0 while the screen is up comes from a connect job (its
// 6 by 0x82C5A420, then the fall back to 3) or the server's disconnect (8, then 3: 0x82C59AF8).
fn disconnect_popup(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.friend_screen.disconnect != Disconnect::None {
        fe.note(format!(
            "friends: offline again, the disconnect popup not raised twice ({:?})",
            fe.friend_screen.disconnect
        ));
        return;
    }
    let (onln, plug) = crate::game::signin::status::platform_tags(env.ridernet.link());
    let key = match onln && plug {
        true => "TXT_ACTIVITYFEED_NETWORK_DISCONNECT_BODY",
        false => "TXT_ACTIVITYFEED_FIRST_PARTY_DISCONNECT_BODY",
    };
    let text = env.loc.text(key).to_string();
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, text);
    env.nav_events.push(NETWORK_DISCONNECT_POPUP.into());
    fe.friend_screen.disconnect = Disconnect::Raised;
    fe.note(format!("friends: offline (0x8261B5C8): {key}, {NETWORK_DISCONNECT_POPUP}"));
}

pub fn frame(fe: &mut FrontEnd, env: &mut FeEnv) {
    let link = env.ridernet.link();
    if link == crate::game::ridernet::Link::SignedOut && fe.friends.session() {
        fe.note("friends: signed out; the account's friends dropped");
        fe.friends.reset(env.ridernet.online());
        super::friend_card::abandon(fe, env);
        fe.friend_screen.port_rows.retain(|r| *r == PortRow::Add);
    }
    fe.friends.listen(env.ridernet.notifications());
    fe.friends.set_me(env.ridernet.me());
    fe.friends.controller = i64::from(env.values.int(crate::game::fe::pads::USER_CONTROLLER_ID));
    let now = std::time::Instant::now();
    fe.friends.poll_requests(env.ridernet.online(), link == crate::game::ridernet::Link::Connected, now);
    if fe.friends.take_globe_repost() {
        crate::game::signin::feed::globe_repost(fe, env);
    }
    if fe.friends.refresh_due() {
        challenges::counted(fe, env.values, env.live_events.0, |friends, counts| friends.refresh_records(Some(counts)));
    }
    if let Some((count, name)) = fe.friends.take_new_friends() {
        post_new_friends(fe, env.loc, count, &name);
    }
    update_card(fe, env);
    update(fe, env);
}

fn post_new_friends(fe: &mut FrontEnd, loc: &mut Localization, count: i32, name: &str) {
    let title = match count {
        1 => loc.format("TXT_FRIEND_UPDATE_TITLE_SINGLE", &[name]),
        n => loc.format("TXT_FRIEND_UPDATE_TITLE_MULTI", &[&n.to_string()]),
    };
    let n = super::notify::Notification {
        kind: KIND_FRIENDS,
        id: 0,
        title,
        message: loc.text("TXT_FRIEND_UPDATE_DESC"),
        icon: super::notify::GENERIC_ICON.into(),
    };
    fe.note(format!("notification: {count} new friend(s)"));
    super::notify::add(fe, super::notify::Record::keyed(n, u32::MAX));
}

pub const KIND_FRIENDS: u32 = 4;
