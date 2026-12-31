//! `avaevents`, RiderNet's Events page (round rnfriendjoin1) on the generated view `ava_events`: the live events the
//! player can join now — the ones the game's cache holds, so exactly those the globe shows (the operator's, the
//! friends', those the online friends are in, and the strangers' public ones, read while the page is up:
//! `EventCache::browse_public`) —, ordered and bounded ([`rows`]), each with its drop, time left, riders, how many of
//! them are there now (`game::event_riders::list`) and entry fee; A opens the event's drop screen
//! (`fe::ridernet::event_join::join`), B returns to RiderNet's home.
// Docs/architecture/ridernet-friends.md §9.14

use std::collections::BTreeMap;

use super::bounded;
use super::maps::Window;
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::event_riders::glue::here;
use crate::game::fe::ridernet::event_join;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::liveevents::cache::{Entry, EventCache};
use crate::game::loc::Localization;
use crate::game::ridernet::Link;
use ssx_ridernet_proto::liveevents::{EventId, Network};

pub const DP: &str = "dp_ava_events";
pub const DP_ROWS: &str = "dp_ava_events_rows";
pub const DP_ROWS_INDEX: &str = "dp_ava_events_rows_index";
pub const DP_DETAILS: &str = "dp_ava_events_details";
pub const DP_WINDOW: &str = "dp_ava_events_window";
const ALL: [&str; 5] = [DP, DP_ROWS, DP_ROWS_INDEX, DP_DETAILS, DP_WINDOW];
/// The nav event that opens the page (the overlay's `ActivityFeed` transition) and the one back to RiderNet's home.
pub const OPEN: &str = "go_to_ava_events";
const HOME: &str = "go_to_activity_feed_home";

/// The events listed at most.
// Docs/architecture/ridernet-friends.md §9.14
// PORT(choice): 256 of the cache's 1 024, in the page's order, so the ones left out are the strangers' that end last;
// the console had no list of its events (its globe showed the ones of the drop looked at).
pub const MAX_ROWS: usize = 256;
/// Seconds between two readings of the cache while the page is up (the time left counts in seconds).
const REFRESH_S: f64 = 1.0;
/// The friends named in the details at most, and a name's length in characters.
const MAX_NAMES: usize = 2;
const MAX_NAME: usize = 24;

/// Whose event a row is, in the page's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The operator's, open to everyone.
    Official,
    /// A custom one of the player's friendships, or any a friend is in now.
    Friends,
    /// A stranger's public one.
    Public,
}

/// A row: the event's entry as the cache held it when it was read.
#[derive(Clone, Debug)]
pub struct Row {
    pub kind: Kind,
    pub entry: Entry,
}

/// The provider's state.
#[derive(Clone, Debug, Default)]
pub struct Events {
    pub active: bool,
    pub rows: Vec<Row>,
    pub window: Window,
    /// Seconds until the cache is read again.
    timer: f64,
    /// What the texts read beside the rows, as of that reading: the hub's clock (s), whether RiderNet is connected and
    /// whether Global Events are open (UI 0xA3).
    now: u32,
    online: bool,
    events_menu: bool,
}

/// The rows of the events in `cache` that can be opened at `now` (a drop, not over): the operator's first, then the
/// friends' and those a friend is in (`friends_in`), then the public ones; in each the one that ends first first, the
/// lower id at the same second; at most [`MAX_ROWS`].
// Docs/architecture/ridernet-friends.md §9.14
// PORT(choice): the order is the operator's events, the friends', the strangers', and in each the time left: what the
// player most likely looks for is on the first page, and an event about to end is seen before it does. The console
// had no such list.
pub fn rows(cache: &EventCache, friends_in: &dyn Fn(EventId) -> bool, now: u32) -> Vec<Row> {
    let mut keyed: BTreeMap<(Kind, u32, EventId), &Entry> = BTreeMap::new();
    for e in cache.entries.iter().filter(|e| listed(e, now)) {
        keyed.insert((kind(e, friends_in(e.event)), e.ends_at, e.event), e);
    }
    keyed.into_iter().take(MAX_ROWS).map(|((kind, ..), e)| Row { kind, entry: e.clone() }).collect()
}

/// How many rows the page has once the strangers' public events are read ([`rows`]): the held ones, and the running
/// public ones the service counts beside them.
pub fn open_count(cache: &EventCache, now: u32) -> usize {
    let (public, other): (Vec<_>, Vec<_>) =
        cache.entries.iter().filter(|e| listed(e, now)).partition(|e| e.degs == Network::Public as u8);
    let running = cache.public_totals().values().fold(0usize, |n, d| n.saturating_add(d.events as usize));
    other.len().saturating_add(running.max(public.len())).min(MAX_ROWS)
}

/// "6 events".
pub fn count_text(loc: &mut Localization, n: usize) -> String {
    match n {
        1 => loc.text("TXT_AVA_EVENTS_COUNT_ONE"),
        n => loc.format("TXT_AVA_EVENTS_COUNT", &[&n.to_string()]),
    }
}

/// The event is running and has its drop.
fn listed(e: &Entry, now: u32) -> bool {
    e.drop.valid() && now < e.ends_at
}

fn kind(e: &Entry, friend_in: bool) -> Kind {
    // (`DEGS` up to 2 is a reach along the friendships, above it everyone's)
    match (e.official(), friend_in || e.degs <= 2) {
        (true, _) => Kind::Official,
        (false, true) => Kind::Friends,
        (false, false) => Kind::Public,
    }
}

pub fn activate(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.ava.events = Events { active: true, ..Events::default() };
    env.live_events.0.browse_public(true);
    read(fe, env);
    fe.note(format!("events: open, {} listed", fe.ava.events.rows.len()));
}

pub fn deactivate(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.ava.events.active = false;
    env.live_events.0.browse_public(false);
}

/// The rows read from the cache, the highlight on the event it was on.
fn read(fe: &mut FrontEnd, env: &mut FeEnv) {
    let (cache, now) = (&*env.live_events.0, env.live_events.1);
    let in_now = |e: EventId| fe.friend_events.reader.friends.values().any(|f| *f == Some(e));
    let rows = rows(cache, &in_now, now);
    let v = &mut fe.ava.events;
    (v.timer, v.now, v.online) = (REFRESH_S, now, env.ridernet.link() == Link::Connected);
    v.events_menu = env.values.bool(event_join::FLOW_GLOBAL_EVENTS_MENU_ENABLED);
    let keep = v.rows.get(v.window.selected()).map(|r| r.entry.event);
    let w = &mut v.window;
    if let Some(at) = keep.and_then(|id| rows.iter().position(|r| r.entry.event == id)) {
        w.first = at.saturating_sub(w.focus).min(rows.len().saturating_sub(w.rows));
        w.focus = at - w.first;
    }
    w.clamp(rows.len());
    v.rows = rows;
    fe.publish.extend(ALL.map(String::from));
}

/// The numbers of who is at the events changed: the rows and the details published again.
pub fn numbers_changed(fe: &mut FrontEnd) {
    if fe.ava.events.active {
        fe.publish.extend([DP_ROWS, DP_DETAILS].map(String::from));
    }
}

/// One FE update while the page is up.
pub fn update(fe: &mut FrontEnd, env: &mut FeEnv, dt: f64) {
    if !fe.ava.events.active {
        return;
    }
    fe.ava.events.timer -= dt.max(0.0);
    if fe.ava.events.timer <= 0.0 {
        read(fe, env);
    }
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    let len = fe.ava.events.rows.len();
    let w = &mut fe.ava.events.window;
    let moved = match action {
        "A_AvaEventsSetup" => {
            let (rows, band) = (param.field("maxData"), param.field("unselectableData"));
            if rows.is_finite() && (1.0..=32.0).contains(&rows) && band.is_finite() && band >= 0.0 {
                w.rows = rows as usize;
                w.band = (band as usize).min(w.rows - 1);
            }
            w.clamp(len);
            true
        }
        "A_AvaEventsRequestData" if param.number.is_finite() => w.step(param.number.clamp(-64.0, 64.0) as i64, len),
        "A_AvaEventsPage" if param.number.is_finite() => w.page(param.number.signum() as i64, len),
        "A_AvaEventsJoin" => {
            let event = fe.ava.events.rows.get(fe.ava.events.window.selected()).map(|r| r.entry.event);
            let joined = event.is_some_and(|e| event_join::join(fe, env, e));
            fe.play_sound(if joined { 2 } else { 3 });
            false
        }
        "A_AvaEventsWatch" => {
            let event = fe.ava.events.rows.get(fe.ava.events.window.selected()).map(|r| r.entry.event);
            let watched = event.is_some_and(|e| event_join::watch(fe, env, e));
            fe.play_sound(if watched { 2 } else { 3 });
            false
        }
        "A_AvaEventsBack" => {
            env.nav_events.push(HOME.into());
            false
        }
        _ => false,
    };
    if moved {
        fe.publish.extend(ALL.map(String::from));
    }
}

/// Whose event the row is: the list names a custom event by its creator alone, the details in a sentence (`whole`).
fn owner(fe: &FrontEnd, loc: &mut Localization, r: &Row, whole: bool) -> String {
    // (`ENAM`: a custom event's is its creator's name)
    let name = bounded(&r.entry.name, MAX_NAME, fe.ava.glyphs.as_ref());
    match (r.kind, name.is_empty(), whole) {
        (Kind::Official, ..) => loc.text("TXT_GLOBAL_EVENT"),
        (_, true, _) => loc.text("TXT_AVA_EVENTS_CUSTOM"),
        (_, false, true) => loc.format("TXT_AVA_EVENTS_BY", &[&name]),
        (_, false, false) => name,
    }
}

/// The friends in `event`, by name, the first [`MAX_NAMES`] and how many more.
fn friends_line(fe: &FrontEnd, loc: &mut Localization, event: EventId) -> Option<String> {
    let in_it = |id: u64| fe.friend_events.of(id) == Some(Some(event));
    let in_event: Vec<_> = fe.friends.records.iter().filter(|r| in_it(r.id)).collect();
    let name = |name: &str| bounded(name, MAX_NAME, fe.ava.glyphs.as_ref());
    let mut names = in_event.iter().take(MAX_NAMES).map(|r| name(&r.name)).collect::<Vec<_>>().join(", ");
    match in_event.len() {
        0 => return None,
        n if n > MAX_NAMES => names += &format!(" +{}", n - MAX_NAMES),
        _ => {}
    }
    Some(event_join::labelled(loc, "TXT_LIVE_EVENT_FRIENDS_IN_EVENTS", &names))
}

fn set(cx: &mut Ctx, o: &Value, k: &str, v: Value) {
    let _ = cx.set_member(o, k, v);
}

/// The page's data objects.
pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization, dp: &str) -> Option<Value> {
    let v = &fe.ava.events;
    let selected = v.rows.get(v.window.selected());
    let refused = |r: &Row| event_join::check(v.events_menu, Some(&r.entry), v.now).err();
    match dp {
        DP => {
            let o = Value::Object(cx.new_object());
            for (k, key) in [
                ("title", "TXT_M_GLOBAL_EVENTS"),
                ("colEvent", "TXT_AVA_EVENTS_COL_EVENT"),
                ("colDrop", "TXT_AVA_EVENTS_COL_DROP"),
                ("colTime", "TXT_AVA_EVENTS_COL_TIME"),
                ("colRiders", "TXT_AVA_EVENTS_COL_RIDERS"),
                ("colHere", "TXT_AVA_EVENTS_COL_HERE"),
                ("colFee", "TXT_AVA_EVENTS_COL_FEE"),
            ] {
                let text = loc.text(key);
                set(cx, &o, k, Value::str(&text));
            }
            let empty = match (v.rows.is_empty(), v.online) {
                (false, _) => String::new(),
                (true, true) => loc.text("TXT_AVA_EVENTS_EMPTY"),
                (true, false) => loc.text("TXT_AVA_EVENTS_OFFLINE"),
            };
            set(cx, &o, "empty", Value::str(&empty));
            let refusal = selected.and_then(refused);
            let status = match (refusal, v.rows.len()) {
                (Some(why), _) => why.text(loc),
                (None, n) => count_text(loc, n),
            };
            set(cx, &o, "status", Value::str(&status));
            set(cx, &o, "bJoin", Value::Bool(selected.is_some() && refusal.is_none()));
            set(cx, &o, "bWatch", Value::Bool(selected.is_some() && refusal.is_none()));
            set(cx, &o, "bPages", Value::Bool(v.rows.len() > v.window.rows));
            Some(o)
        }
        DP_ROWS_INDEX => Some(Value::Number(v.window.focus as f64)),
        DP_WINDOW => Some(super::window_object(cx, v.rows.len(), v.window.first)),
        DP_ROWS => {
            let mut out = Vec::new();
            for r in v.rows.iter().skip(v.window.first).take(v.window.rows) {
                let e = &r.entry;
                let o = Value::Object(cx.new_object());
                let [time, riders, fee] = event_join::facts(loc, e, v.now);
                let (event, drop) = (owner(fe, loc, r, false), event_join::drop_title(fe, loc, e));
                // Docs/research/ui.md §38.1
                // PORT(choice): how many are there now in a column of its own beside those who entered, empty where
                // nobody is, so the events with riders stand out; the console had no such list.
                let here = fe.event_riders.list.of(e.event).map_or_else(String::new, |n| loc.currency(n.into(), false));
                for (k, text) in [
                    ("strEvent", event),
                    ("strDrop", drop),
                    ("strTime", time),
                    ("strRiders", riders),
                    ("strHere", here),
                    ("strFee", fee),
                ] {
                    set(cx, &o, k, Value::str(&text));
                }
                set(cx, &o, "bEnabled", Value::Bool(refused(r).is_none()));
                set(cx, &o, "bFocusable", Value::Bool(true));
                out.push(o);
            }
            Some(Value::Object(cx.new_array(out)))
        }
        DP_DETAILS => {
            let o = Value::Object(cx.new_object());
            set(cx, &o, "bShown", Value::Bool(selected.is_some()));
            let Some(r) = selected else { return Some(o) };
            let e = &r.entry;
            let panel = crate::game::fe::globe::panel::drop_fields(fe, loc, e.drop.key());
            let kind = panel.as_ref().map(|p| crate::game::presence::plain(&p.event_type)).unwrap_or_default();
            let [time, riders, fee] = event_join::facts(loc, e, v.now);
            let pot = loc.currency(e.pool, false);
            // (who has joined has paid)
            let cost = match e.joined {
                true => loc.text("TXT_AVA_EVENTS_JOINED"),
                false => event_join::labelled(loc, event_join::FEE_LABEL, &fee),
            };
            // ("Total Riders: 12 • 3 here": one line, as the panel has no room for another)
            let riders = match fe.event_riders.list.of(e.event) {
                Some(n) => format!("{riders} \u{2022} {}", here(loc, n)),
                None => riders,
            };
            let mut about = vec![
                event_join::labelled(loc, event_join::TIME_LABEL, &time),
                event_join::labelled(loc, "TXT_LIVEEVENT_NUM_USERS_LABEL", &riders),
                event_join::labelled(loc, "TXT_LIVEEVENT_DROP_REWARD_LABEL", &pot),
                cost,
            ];
            if let Some(needs) = panel.map(|p| p.requirements).filter(|r| !r.is_empty()) {
                about.push(crate::game::presence::plain(&needs));
            }
            if e.max_gear_level > 0 {
                about.push(event_join::labelled(loc, "TXT_LIVEEVENT_EVENT_GEAR_LEVEL", &e.max_gear_level.to_string()));
            }
            about.extend(friends_line(fe, loc, e.event));
            let drop = event_join::drop_title(fe, loc, e);
            let owner = owner(fe, loc, r, true);
            for (k, text) in [("drop", drop), ("owner", owner), ("kind", kind), ("about", about.join("\n"))] {
                set(cx, &o, k, Value::str(&text));
            }
            Some(o)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
