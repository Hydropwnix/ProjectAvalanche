use ssx_ridernet_proto::chat::Room;
use ssx_ridernet_proto::event_riders::RidersNow;
#[cfg(feature = "net")]
use ssx_ridernet_proto::event_riders::{MAX_NAMED, Riders};
use ssx_ridernet_proto::heat::PlayerState;
use ssx_ridernet_proto::liveevents::EventId;
#[cfg(feature = "net")]
use ssx_ridernet_proto::social::Person;

use super::list::ListReader;
#[cfg(feature = "net")]
use super::said::{Said, What};
use super::{Reader, Wanted};
use crate::game::GameUi;
use crate::game::fe::FrontEnd;
use crate::game::fe::ava::events;
#[cfg(feature = "net")]
use crate::game::fe::ava::session::chat::{self, channels::Channel};
#[cfg(feature = "net")]
use crate::game::fe::ava::spoken;
use crate::game::fe::globe::custom_list;
use crate::game::fe::screens::id;
use crate::game::friend_events::Session;
use crate::game::liveevents::LiveEvents;
use crate::game::loc::Localization;
use crate::game::ridernet::Link;

// PORT(choice): as the ride's HUD comes up the service is asked again and the chat says who is there, in place of the
// line of the way in: that one is told as the player comes to the event, on its drop screen, is gone from the rows over
// the ride (10 s) before the level is loaded, and may be wrong by then. Without an answer in 10 s nothing is said, never
// what was true before. The console had no text chat.
#[cfg(feature = "net")]
const GREET_S: f64 = 10.0;

#[derive(Default)]
pub struct InEvent {
    pub room: Option<Room>,
    pub reader: Reader,
    pub list: ListReader,
    pub rows: Vec<EventId>,
    #[cfg(feature = "net")]
    pub(crate) greets: Option<(Room, f64)>,
}

impl InEvent {
    pub fn now(&self) -> Option<&RidersNow> {
        self.reader.of(self.room?)
    }

    pub fn at_row(&self, i: usize) -> Option<u32> {
        self.list.of(*self.rows.get(i)?)
    }
}

pub fn here(loc: &mut Localization, count: u32) -> String {
    let count = loc.currency(i64::from(count), false);
    loc.format("TXT_AVA_EVENTS_HERE", &[&count])
}

impl LiveEvents {
    pub fn riding_heat(&self) -> Option<u32> {
        let heat = &self.heat;
        let riding = self.head_to_head()
            && heat.heat != u32::MAX
            && heat.ended != Some(heat.heat)
            && heat.local != PlayerState::Quit.value();
        riding.then_some(heat.heat)
    }
}

// PORT(choice): the event's drop screen, the gear screens after it, the pause and the results: the timer stands in the
// same corner on all of them, so the number is always found in one place, before the ride and in its breaks. Over the
// ride itself nothing is added to the HUD: the chat's lines say who comes and goes. The console's screens show how many
// entered the event ("Total Riders"), never who is there.
fn timer_screen(fe: &FrontEnd) -> bool {
    matches!(
        fe.screen,
        id::GLOBAL_DROP | id::EQUIPMENT | id::EQUIPMENT_INVENTORY | id::PAUSE | id::RESULTS | id::LIVE_EVENT_RESULTS
    )
}

#[cfg(feature = "net")]
pub(crate) fn chat_shows(fe: &FrontEnd) -> bool {
    fe.ava.session.chat.asked || fe.ava.session.quick.active || fe.event_riders.greets.is_some()
}

#[cfg(not(feature = "net"))]
fn chat_shows(_: &FrontEnd) -> bool {
    false
}

pub fn line(fe: &FrontEnd, loc: &mut Localization) -> Option<String> {
    let now = fe.event_riders.now().filter(|_| timer_screen(fe) && !fe.ava.hud.open)?;
    let count = loc.currency(i64::from(now.count), false);
    Some(loc.format("TXT_AVA_RIDERS_HERE", &[&count]))
}

#[cfg(feature = "net")]
pub(crate) fn others(fe: &FrontEnd) -> Option<u32> {
    let s = &fe.ava.session;
    if s.active {
        return u32::try_from(s.players.iter().filter(|p| !p.own).count()).ok();
    }
    fe.event_riders.now().map(|now| now.count)
}

#[cfg(feature = "net")]
pub(crate) fn told(fe: &mut FrontEnd, room: Room, what: What, riders: &Riders) {
    fe.event_riders.reader.stale();
    if !riders.is_empty() || what == What::Here {
        say(fe, room, what, riders);
    }
}

#[cfg(feature = "net")]
fn say(fe: &mut FrontEnd, room: Room, what: What, riders: &Riders) {
    let glyphs = fe.ava.glyphs.as_ref();
    let one = |p: &Person| (spoken(p.name.as_str(), glyphs), chat::account_key(p.entity));
    let said = Said::new(what, riders.named.iter().map(one).collect(), riders.more).of_heat(room.heat.is_some());
    let channel = if room.heat.is_some() { Channel::Heat } else { Channel::Event };
    let now = fe.time;
    fe.ava.session.chat.riders(channel, said, now);
}

#[cfg(feature = "net")]
pub(crate) fn greet(fe: &mut FrontEnd) {
    fe.event_riders.greets = fe.event_riders.room.map(|room| (room, fe.time + GREET_S));
}

#[cfg(feature = "net")]
pub(crate) fn greeting(fe: &mut FrontEnd) {
    let Some((room, until)) = fe.event_riders.greets else { return };
    if fe.event_riders.room != Some(room) || fe.time > until {
        fe.event_riders.greets = None;
        return;
    }
    let Some(now) = fe.event_riders.now() else { return };
    let riders = now.riders.as_ref().map(|all| {
        let named: Vec<Person> = all.iter().take(MAX_NAMED).cloned().collect();
        let more = now.count.saturating_sub(u32::try_from(named.len()).unwrap_or(u32::MAX));
        Riders { named, more }
    });
    fe.event_riders.greets = None;
    if let Some(riders) = riders {
        say(fe, room, What::Here, &riders);
    }
}

fn listed(fe: &FrontEnd) -> Vec<EventId> {
    if fe.ava.events.active {
        return fe.ava.events.rows.iter().map(|r| r.entry.event).collect();
    }
    custom_list::numbered(fe, &fe.event_riders.rows).to_vec()
}

impl GameUi {
    pub(crate) fn event_riders_rows(&mut self) {
        let Some(fe) = self.fe.as_mut().filter(|fe| fe.globe.custom_list_open) else { return };
        fe.event_riders.rows.clone_from(&self.live_events.cache.rows);
    }

    pub(crate) fn event_riders_frame(&mut self, dt: f32) {
        let (heat, entered) = (self.live_events.riding_heat(), self.live_events.entered_event());
        let Some(fe) = self.fe.as_mut() else { return };
        let room = fe.friend_events.current.map(|event| Room { event, heat });
        fe.event_riders.room = room;
        let ridernet = self.ridernet.get();
        let on = fe.ava.hub.on && ridernet.link() == Link::Connected;
        let me = ridernet.me().map(|m| m.id).filter(|_| on);
        let session = me.map(|me| Session { me, connection: ridernet.notifications().connections() });
        let shows = timer_screen(fe) || chat_shows(fe);
        let wanted = room.filter(|_| shows).map(|room| Wanted { room, names: entered == Some(room.event) });
        let told = fe.event_riders.reader.update(dt, ridernet.online(), session, wanted);
        if let Some(why) = told.failed {
            fe.note(format!("ridernet: {why}"));
        }
        #[cfg(feature = "net")]
        {
            fe.ava.session.chat.dirty |= told.changed;
            greeting(fe);
        }
        let events = listed(fe);
        let told = fe.event_riders.list.update(dt, ridernet.online(), session, events);
        if let Some(why) = told.failed {
            fe.note(format!("ridernet: {why}"));
        }
        if told.changed {
            events::numbers_changed(fe);
            custom_list::numbers_changed(fe);
        }
    }
}
