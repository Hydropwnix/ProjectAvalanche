use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::challenges::entries::{START_MIN_MS, clock_text};
use crate::game::fe::ava::bounded;
use crate::game::fe::flow::{DropScreen, drop_message};
use crate::game::fe::globe::live::RESERVED_DROP_COST;
use crate::game::fe::savemgr::{self, Listener};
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

pub const PROVIDER: &str = "avafeedevents";
pub const DP: &str = "dp_ava_feed_events";
const OPEN: &str = "ava_feed_events_open";
const CLOSE: &str = "ava_feed_events_close";
pub const SAVE_MODE: i32 = 3;
const MAX_DROP: usize = 48;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Strip {
    pub shown: bool,
    pub home: bool,
    pub title: String,
    pub drop: String,
    pub time: String,
    pub fee: String,
    pub join: bool,
    pub events: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Joining {
    pub page: Page,
    pub strip_up: bool,
    asked: Option<bool>,
    pub strip: Strip,
    pub event: Option<EventId>,
    /// The event the player asked to watch on the Events page and its drop, until the equipment screen's join.
    pub watch: Option<(EventId, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Locked,
    Gone,
    Ending,
    Package(DropKey),
}

impl Refusal {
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

pub fn check(events_menu: bool, entry: Option<&Entry>, now: u32) -> Result<u32, Refusal> {
    let e = entry.filter(|e| e.drop.valid());
    check_time(events_menu, e.map(|e| (e.drop.key(), e.ends_at)), now)
}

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

pub fn entry_saved(fe: &mut FrontEnd, env: &mut FeEnv) {
    savemgr::owner_destroyed(fe, Listener::EventEntry);
    start(fe, env);
}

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

pub fn frame(fe: &mut FrontEnd, env: &mut FeEnv, dt: f32) {
    let connected = env.ridernet.link() == Link::Connected;
    let me = env.ridernet.me().map(|u| u.id).filter(|_| connected);
    let connection = env.ridernet.notifications().connections();
    let shown = fe.ava.options.kept.show_my_event;
    let f = &mut fe.friend_events;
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
        fe.friends.records_dirty = true;
    }
    show_strip(fe, env);
    let strip = strip(fe, env);
    if fe.event_join.strip != strip {
        fe.event_join.strip = strip;
        fe.publish.push(DP.into());
    }
}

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

fn highlighted(fe: &FrontEnd) -> Option<Option<EventId>> {
    let s = &fe.friend_screen;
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

pub fn drop_title(fe: &FrontEnd, loc: &mut Localization, e: &Entry) -> String {
    title_of(fe, loc, e.track)
}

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

pub const TIME_LABEL: &str = "TXT_LIVEEVENT_EVENT_DURATION";
pub const FEE_LABEL: &str = "TXT_LIVEEVENT_DROP_ENTRY_FEE_LABEL";

pub fn labelled(loc: &mut Localization, label: &str, value: &str) -> String {
    format!("{} {value}", loc.text(label))
}

pub fn facts(loc: &mut Localization, e: &Entry, now: u32) -> [String; 3] {
    let riders = loc.currency(i64::from(e.players), false);
    [clock_text(remaining_ms(e.ends_at, now)), riders, loc.currency32(e.entry_fee, false)]
}

pub fn activate(fe: &mut FrontEnd) {
    fe.event_join.strip_up = true;
    fe.publish.push(DP.into());
}

pub fn deactivate(fe: &mut FrontEnd) {
    fe.event_join.strip_up = false;
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    match action {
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
