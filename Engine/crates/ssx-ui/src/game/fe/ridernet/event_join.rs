//! Joining a live event from RiderNet (round rnfriendjoin1): the friends' events read and the player's own told
//! ([`crate::game::friend_events`]), the strip on RiderNet's home and friends page (`views/ava_feedevents.json`: the
//! event the highlighted friend is in with Join, the home's way to the Events page), and the way from RiderNet to an
//! event's drop screen, which the Events page (`fe::ava::events`) takes too.
// Docs/architecture/ridernet-friends.md §9.14

use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::challenges::entries::{START_MIN_MS, clock_text};
use crate::game::fe::ava::bounded;
use crate::game::fe::flow::{DropScreen, drop_message};
use crate::game::fe::globe::live::RESERVED_DROP_COST;
use crate::game::fe::savemgr::{self, Listener};
use crate::game::fe::screens::id;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::friend_events::Session;
use crate::game::friends::screen::STATE_FRIEND;
use crate::game::liveevents::cache::Entry;
use crate::game::liveevents::clock::remaining_ms;
use crate::game::liveevents::packages;
use crate::game::loc::Localization;
use crate::game::ridernet::Link;
use crate::game::value_names::ui_key;
use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::liveevents::EventId;

pub const FLOW_GLOBAL_EVENTS_MENU_ENABLED: u16 = ui_key("FLOW_GlobalEventsMenuEnabled");

/// The strip's provider, its data and its nav events (`nav/overlay.json`, on `main`).
pub const PROVIDER: &str = "avafeedevents";
pub const DP: &str = "dp_ava_feed_events";
const OPEN: &str = "ava_feed_events_open";
const CLOSE: &str = "ava_feed_events_close";
/// The save's end mode of a join (`friends::save_ended`; the console's are 0, 1 and 2).
pub const SAVE_MODE: i32 = 3;
/// The longest drop name shown, in characters.
const MAX_DROP: usize = 48;

/// RiderNet's page that is up, by the view model that named the friends provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    None,
    Home,
    Friends,
    Events,
}

impl Page {
    pub fn of(view_model: &str) -> Page {
        match view_model {
            "activityfeedhome" => Page::Home,
            "activityfeedfriends" => Page::Friends,
            "avaevents" => Page::Events,
            _ => Page::None,
        }
    }
}

/// The strip's texts and prompts as last published.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Strip {
    pub shown: bool,
    /// On RiderNet's home, whose strip is wider: its prompt line names the chat's key too (`port::chat_prompt`).
    pub home: bool,
    pub title: String,
    pub drop: String,
    pub time: String,
    pub fee: String,
    /// The prompts: Join Event (the highlighted friend's), Events (the page of all of them).
    pub join: bool,
    pub events: bool,
}

/// The joining's state.
#[derive(Clone, Debug, Default)]
pub struct Joining {
    pub page: Page,
    /// The strip's view is up (its provider lives), and what its nav event was last asked to make it.
    pub strip_up: bool,
    asked: Option<bool>,
    pub strip: Strip,
    /// The event joined once the save ended.
    pub event: Option<EventId>,
    /// The event the player asked to watch on the Events page and its drop, until the equipment screen's join or the
    /// way back from its drop screen ([`frame`]).
    pub watch: Option<(EventId, u32)>,
}

/// Why an event cannot be joined from RiderNet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Global Events are not open yet (UI 0xA3 clear), as the console's "Go to Event".
    Locked,
    /// The cache has no such event with a drop: over, withdrawn, or not the player's to enter.
    Gone,
    /// Less than a minute left ([`START_MIN_MS`]).
    Ending,
    /// The game does not have the event's drop: it is a DLC package's that is not installed.
    Package(DropKey),
}

impl Refusal {
    /// The refusal as the player reads it.
    // Docs/research/ridernet/r08b-dlc-drops.md §4
    // PORT(choice): an event on a drop the game does not have is refused with the package it needs, by the game's own
    // name of the place (TXT_NM_RNG_MNT_EDDIE, TXT_NM_RNG_JAPAN); a friend's event, a card in the chat, a link and an
    // invite name such events. The console said nothing: it asked for its own drops' events only (0x824AFAB0), let a
    // friend's joined post on another drop go (0x8245B220) and made no drop of such an event's record (0x824161FC). Its
    // texts have the label of a range not bought (TXT_DLC_RANGE, "Unlockable %1s") and the store's lines, none that
    // says what an event needs.
    pub fn text(self, loc: &mut Localization) -> String {
        match self {
            Refusal::Locked => loc.text("TXT_AVA_EVENTS_LOCKED"),
            Refusal::Gone => loc.text("TXT_LIVEEVENT_EVENT_OVER"),
            Refusal::Ending => loc.text("TXT_AVA_EVENTS_ENDING"),
            Refusal::Package(track) => match packages::place(track) {
                Some(place) => {
                    let place = loc.text(place);
                    loc.format("TXT_AVA_EVENTS_PACKAGE", &[&place])
                }
                None => loc.text("TXT_AVA_EVENTS_NO_DROP"),
            },
        }
    }
}

/// Whether the event can be joined from RiderNet: the rule of the console's own way from RiderNet to an event, a
/// friend's custom event (0x8246A5F8: UI 0xA3 with 60 000 ms or more left), and its drop to open. The fee, the gear
/// level, the survive rules and everything else are the drop screen's and the equipment screen's, as from the globe.
pub fn check(events_menu: bool, entry: Option<&Entry>, now: u32) -> Result<u32, Refusal> {
    let e = entry.filter(|e| e.drop.valid());
    check_time(events_menu, e.map(|e| (e.drop.key(), e.ends_at)), now)
}

/// The same rule for an event the cache need not hold yet: what it is on and when it ends.
pub(super) fn check_time<T>(events_menu: bool, event: Option<(T, u32)>, now: u32) -> Result<T, Refusal> {
    if !events_menu {
        return Err(Refusal::Locked);
    }
    let Some((on, ends_at)) = event.filter(|(_, ends_at)| now < *ends_at) else { return Err(Refusal::Gone) };
    if remaining_ms(ends_at, now) < START_MIN_MS {
        return Err(Refusal::Ending);
    }
    Ok(on)
}

pub(super) fn checked(env: &FeEnv, event: EventId) -> Result<u32, Refusal> {
    let (cache, now) = (&*env.live_events.0, env.live_events.1);
    let menu = env.values.bool(FLOW_GLOBAL_EVENTS_MENU_ENABLED);
    match cache.without_drop(event) {
        Some(elsewhere) => Err(check_time(menu, Some(elsewhere), now).map_or_else(|why| why, Refusal::Package)),
        None => check(menu, cache.get(event), now),
    }
}

/// Join from a RiderNet page: the way of the console's "Go to Event" (`A_ActivityFeedFriendChallengeSelectItem`,
/// 0x8261BBD0…0x8261BC84) — the reserved fee of a drop left behind goes back, the save, then [`start`]. False when
/// the event cannot be joined or a join is under way.
// Docs/architecture/ridernet-friends.md §9.14
// PORT(choice): a friend's event and the Events page's rows open the event's drop screen the way the friends page's
// "Go to Event" does (the reserved fee back, the save, close_activity_feed, message 0x8983A20F {0x11, drop}), so the
// drop screen and the equipment screen make every check they make from the globe and take the fee there. The console's
// RiderNet opened only the custom events a friend had posted, its only other way into an event was the globe.
pub fn join(fe: &mut FrontEnd, env: &mut FeEnv, event: EventId) -> bool {
    if !fe.friend_screen.active || fe.event_join.event.is_some() {
        return false;
    }
    if let Err(why) = go(fe, env, event) {
        fe.note(format!("ridernet: event {} not joined: {why:?}", event.get()));
        return false;
    }
    true
}

// PORT(choice): the Events page's "Watch": the same way to the event's drop screen, the drop then taken without its fee
// and the equipment screen's join a watcher's (`crate::game::liveevents::watch`). The console had no spectator.
pub fn watch(fe: &mut FrontEnd, env: &mut FeEnv, event: EventId) -> bool {
    let Ok(drop) = checked(env, event) else { return false };
    if !join(fe, env, event) {
        return false;
    }
    fe.event_join.watch = Some((event, drop));
    true
}

/// The one way to an event's drop screen from wherever the player is in the menus: from a RiderNet page ([`join`]) with
/// the friends provider's save, from anywhere else (the join entry, [`super::event_entry`]) with a save of its own.
/// Both ends are [`start`]. Not while a join is under way.
pub(super) fn go(fe: &mut FrontEnd, env: &mut FeEnv, event: EventId) -> Result<(), Refusal> {
    checked(env, event)?;
    fe.event_join.watch = None;
    let reserved = env.values.int(RESERVED_DROP_COST);
    if reserved > 0 {
        crate::game::liveevents::fee::credit(&mut fe.profile, env.values, reserved, false, true);
    }
    env.values.set_int(RESERVED_DROP_COST, 0);
    fe.note(format!("ridernet: event {} joined from {:?}", event.get(), fe.event_join.page));
    fe.event_join.event = Some(event);
    if fe.friend_screen.active {
        super::friends::save(fe, env, SAVE_MODE);
    } else {
        fe.savemgr.listen(Listener::EventEntry);
        savemgr::fe_manager_save(fe, env);
    }
    Ok(())
}

/// The end of the save asked for outside RiderNet's pages.
pub fn entry_saved(fe: &mut FrontEnd, env: &mut FeEnv) {
    savemgr::owner_destroyed(fe, Listener::EventEntry);
    start(fe, env);
}

/// The save's end: the event checked again, RiderNet closed and the event's drop screen opened; an event that ended
/// meanwhile leaves the page up.
pub(super) fn start(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some(event) = fe.event_join.event.take() else { return };
    match checked(env, event) {
        Ok(drop) => {
            if fe.friend_screen.active {
                env.nav_events.push("close_activity_feed".into());
            }
            fe.note(format!("ridernet: message 0x8983A20F {{{:#x}, {drop:#010x}}}", DropScreen::GlobalEvents.id()));
            drop_message(fe, env, DropScreen::GlobalEvents, drop);
        }
        Err(why) => {
            fe.play_sound(3);
            super::event_entry::front::gone(fe, env, why);
            fe.note(format!("ridernet: event {} gone while saving: {why:?}", event.get()));
        }
    }
}

/// Each front-end update of the port's layer: the player's event told, the friends' read while a page shows them, the
/// strip's view up on the home and the friends page, its texts.
pub fn frame(fe: &mut FrontEnd, env: &mut FeEnv, dt: f32) {
    // (gone back from the event's screens the wish to watch is over: the drop chosen on the globe later is a rider's)
    let there = matches!(fe.screen, id::GLOBAL_DROP | id::EQUIPMENT | id::EQUIPMENT_INVENTORY);
    if fe.event_join.watch.is_some() && fe.event_join.event.is_none() && !there {
        fe.event_join.watch = None;
    }
    let connected = env.ridernet.link() == Link::Connected;
    let me = env.ridernet.me().map(|u| u.id).filter(|_| connected);
    let connection = env.ridernet.notifications().connections();
    let shown = fe.ava.options.kept.show_my_event;
    let f = &mut fe.friend_events;
    // (a report counts only from the connection the poll opened, the first of which has no number yet)
    let session = me.filter(|_| connection > 0).map(|me| Session { me, connection });
    let failed = f.reporter.update(dt, env.ridernet.online(), session, shown, f.current);
    let wanted = matches!(fe.event_join.page, Page::Friends | Page::Events);
    let told = f.reader.update(dt, env.ridernet.online(), me, wanted);
    for why in failed.into_iter().chain(told.failed) {
        fe.note(format!("ridernet: {why}"));
    }
    if !told.events.is_empty() {
        env.live_events.0.offer(told.events);
    }
    if told.changed {
        // (the details' status: `friends::details`)
        fe.friends.records_dirty = true;
    }
    show_strip(fe, env);
    let strip = strip(fe, env);
    if fe.event_join.strip != strip {
        fe.event_join.strip = strip;
        fe.publish.push(DP.into());
    }
}

/// The strip's view loaded and unloaded with the pages it stands on.
fn show_strip(fe: &mut FrontEnd, env: &mut FeEnv) {
    let j = &mut fe.event_join;
    let want = matches!(j.page, Page::Home | Page::Friends);
    if want == j.strip_up {
        j.asked = None;
    } else if j.asked != Some(want) {
        j.asked = Some(want);
        env.nav_events.push(if want { OPEN } else { CLOSE }.into());
    }
}

/// The highlighted friend's event: `Some(None)` one the player may not enter.
fn highlighted(fe: &FrontEnd) -> Option<Option<EventId>> {
    let s = &fe.friend_screen;
    // (with a friend's challenges open the page is that friend's list, its rows with their own "Go to Event")
    if fe.event_join.page != Page::Friends || !s.challenges.is_empty() {
        return None;
    }
    let record = usize::try_from(s.selected).ok().and_then(|i| fe.friends.records.get(i))?;
    if record.state != STATE_FRIEND {
        return None;
    }
    fe.friend_events.of(record.id)
}

fn strip(fe: &FrontEnd, env: &mut FeEnv) -> Strip {
    let j = &fe.event_join;
    if j.page == Page::None || !fe.friend_screen.challenges.is_empty() {
        return Strip::default();
    }
    let Some(event) = highlighted(fe) else {
        let (cache, now) = (&*env.live_events.0, env.live_events.1);
        let open = crate::game::fe::ava::events::open_count(cache, now);
        let friends = fe.friend_events.reader.friends.len();
        return Strip {
            shown: true,
            home: j.page == Page::Home,
            title: env.loc.text("TXT_M_GLOBAL_EVENTS"),
            drop: env.loc.text("TXT_AVA_EVENTS_HOME"),
            time: crate::game::fe::ava::events::count_text(env.loc, open),
            fee: labelled(env.loc, "TXT_LIVE_EVENT_FRIENDS_IN_EVENTS", &friends.to_string()),
            events: true,
            ..Strip::default()
        };
    };
    let title = env.loc.text("TXT_AVA_EVENTS_FRIEND_IN");
    let mut strip = Strip { shown: true, title, events: true, ..Strip::default() };
    let Some(event) = event else {
        strip.drop = env.loc.text("TXT_AVA_EVENTS_NOT_OPEN");
        return strip;
    };
    let joinable = checked(env, event);
    let (cache, now) = (&*env.live_events.0, env.live_events.1);
    if let Some(e) = cache.get(event).filter(|e| now < e.ends_at) {
        strip.drop = drop_title(fe, env.loc, e);
        let [time, _, fee] = facts(env.loc, e, now);
        strip.time = labelled(env.loc, TIME_LABEL, &time);
        strip.fee = labelled(env.loc, FEE_LABEL, &fee);
    }
    match joinable {
        Ok(_) => strip.join = true,
        Err(why) => {
            if let Refusal::Package(track) = why {
                strip.drop = title_of(fe, env.loc, track);
            }
            (strip.time, strip.fee) = (why.text(env.loc), String::new());
        }
    }
    strip
}

/// An event's drop as the port's lists name it: "mountain • drop".
pub fn drop_title(fe: &FrontEnd, loc: &mut Localization, e: &Entry) -> String {
    title_of(fe, loc, e.track)
}

/// The same of a drop; one the game does not have by its package's place ([`packages::place`]).
pub fn title_of(fe: &FrontEnd, loc: &mut Localization, track: DropKey) -> String {
    let Some(p) = crate::game::fe::globe::panel::drop_fields(fe, loc, track.0) else {
        return packages::place(track).map(|place| loc.text(place)).unwrap_or_default();
    };
    let title = match (p.peak_name.is_empty(), p.drop_name.is_empty()) {
        (false, false) => format!("{} \u{2022} {}", p.peak_name, p.drop_name),
        (true, _) => p.drop_name,
        (false, true) => p.peak_name,
    };
    bounded(&title, MAX_DROP, fe.ava.glyphs.as_ref())
}

/// The disc's labels of an event's facts (the drop screen's and the create screen's), each with its colon.
pub const TIME_LABEL: &str = "TXT_LIVEEVENT_EVENT_DURATION";
pub const FEE_LABEL: &str = "TXT_LIVEEVENT_DROP_ENTRY_FEE_LABEL";

/// A label of the disc's and its value.
pub fn labelled(loc: &mut Localization, label: &str, value: &str) -> String {
    format!("{} {value}", loc.text(label))
}

/// An event's time left, riders and entry fee as texts.
pub fn facts(loc: &mut Localization, e: &Entry, now: u32) -> [String; 3] {
    let riders = loc.currency(i64::from(e.players), false);
    [clock_text(remaining_ms(e.ends_at, now)), riders, loc.currency32(e.entry_fee, false)]
}

/// The strip's view came up, went.
pub fn activate(fe: &mut FrontEnd) {
    fe.event_join.strip_up = true;
    fe.publish.push(DP.into());
}

pub fn deactivate(fe: &mut FrontEnd) {
    fe.event_join.strip_up = false;
}

/// The strip's two buttons: the Events page, and Join for the highlighted friend's event.
pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    match action {
        // (the strip as it is shown: neither button does what its prompt does not say)
        "A_AvaFeedEventsList" if fe.event_join.strip.events && fe.event_join.event.is_none() => {
            fe.play_sound(2);
            env.nav_events.push(crate::game::fe::ava::events::OPEN.into());
        }
        "A_AvaFeedEventsJoin" => {
            if let Some(Some(event)) = highlighted(fe) {
                let sound = if join(fe, env, event) { 2 } else { 3 };
                fe.play_sound(sound);
            }
        }
        _ => {}
    }
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Option<Value> {
    let s = &fe.event_join.strip;
    let o = Value::Object(cx.new_object());
    for (k, v) in [
        ("bFriends", Value::Bool(s.shown && !s.home)),
        ("bHome", Value::Bool(s.shown && s.home)),
        ("title", Value::str(&s.title)),
        ("drop", Value::str(&s.drop)),
        ("time", Value::str(&s.time)),
        ("fee", Value::str(&s.fee)),
        ("bJoin", Value::Bool(s.join)),
        ("bEvents", Value::Bool(s.events)),
    ] {
        let _ = cx.set_member(&o, k, v);
    }
    Some(o)
}

#[cfg(test)]
pub(super) mod tests;
