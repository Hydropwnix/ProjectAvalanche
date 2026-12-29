use std::collections::BTreeMap;

use ssx_ridernet_proto::association::MemberId;
use ssx_ridernet_proto::liveevents::{EventData, EventId, ScoreId};
use ssx_ridernet_proto::social::{Address, Person, Say, SendRequest};

use super::channels::Channel;
use super::rows::{self, Row};
use crate::author::escape;
use crate::game::fe::ava::social::{self, Out};
use crate::game::fe::ridernet::event_entry::front;
use crate::game::fe::ridernet::event_join;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::liveevents::cache::Entry;
use crate::game::loc::Localization;

// PORT(choice): two, so that events shared one after another leave room for what is said. The console had no text
// chat.
const WHOLE: usize = 2;

// PORT(choice): 8, long enough to read the prompt and to reach for the key, and then the bar is the screen's own again;
// the card itself waits in the chat. The console had no text chat.
const OFFERED_SECONDS: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Here,
    Full,
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub drop: String,
    pub facts: [String; 2],
    pub state: State,
}

pub fn drop(fe: &FrontEnd, loc: &mut Localization, event: &EventData) -> String {
    event_join::drop_title(fe, loc, &Entry::from_record(event))
}

fn joinable(card: &social::Card, now: u32) -> bool {
    card.open && !card.full && now < card.event.ends_at
}

pub fn joins(fe: &FrontEnd, env: &FeEnv, event: Option<EventId>) -> Option<EventId> {
    event
        .filter(|event| Some(*event) != fe.friend_events.current)
        .filter(|event| fe.ava.social.cards.get(event).is_some_and(|card| joinable(card, env.live_events.1)))
}

// PORT(choice): one key for one card, the newest, which names the key on itself; another card is joined with Enter on
// its line. Over a ride the closed chat offers none: nothing on the HUD would say so, and a press would ask in the
// middle of the run whether to leave it. The console had no text chat.
pub fn offered(fe: &FrontEnd, env: &FeEnv, rows: Option<&[Row]>) -> Option<EventId> {
    match rows {
        Some(rows) => rows.iter().rev().find_map(|r| joins(fe, env, r.card)),
        None => rows::read(fe)
            .into_iter()
            .rev()
            .take_while(|(l, _)| fe.time - l.at < OFFERED_SECONDS)
            .find_map(|(l, info)| joins(fe, env, info.filter(|_| !l.own).and_then(|i| i.card))),
    }
}

fn made(fe: &FrontEnd, env: &mut FeEnv, card: &social::Card) -> Card {
    let (entry, now) = (Entry::from_record(&card.event), env.live_events.1);
    let loc = &mut *env.loc;
    let over = !card.open || now >= entry.ends_at;
    let [time, riders, fee] = event_join::facts(loc, &entry, now);
    let kind = loc.text(match entry.score {
        ScoreId::Time => "TXT_AVA_CARD_RACE",
        ScoreId::Views => "TXT_AVA_CARD_TRICK",
        ScoreId::Descended => "TXT_AVA_CARD_SURVIVE",
    });
    let to = loc.text(match entry.degs {
        0 => "TXT_FRIENDS_ONLY",
        1 => "TXT_FRIENDS_OF_FRIENDS",
        3 => "TXT_AVA_PUBLIC",
        _ => "TXT_EVERYONE",
    });
    let mut first = vec![kind];
    if !over {
        first.push(event_join::labelled(loc, event_join::TIME_LABEL, &time));
    }
    first.push(event_join::labelled(loc, event_join::FEE_LABEL, &fee));
    let second = [
        event_join::labelled(loc, "TXT_LIVEEVENT_EVENT_OPEN_TO", &to),
        event_join::labelled(loc, "TXT_LIVEEVENT_NUM_USERS_LABEL", &riders),
    ];
    let here = fe.friend_events.current == Some(card.event.event);
    let state = match (over, card.full) {
        (true, _) => State::Over,
        (false, _) if here => State::Here,
        (false, true) => State::Full,
        (false, false) => State::Open,
    };
    Card { drop: drop(fe, loc, &card.event), facts: [first.join(" \u{2022} "), second.join(" \u{2022} ")], state }
}

pub fn whole(fe: &FrontEnd, env: &mut FeEnv, rows: &[Row]) -> BTreeMap<EventId, Card> {
    let mut out = BTreeMap::new();
    for event in rows.iter().rev().filter_map(|r| r.card) {
        if out.len() < WHOLE
            && let Some(card) = fe.ava.social.cards.get(&event)
        {
            out.entry(event).or_insert_with(|| made(fe, env, card));
        }
    }
    out
}

pub fn markup(loc: &mut Localization, card: &Card, key: Option<&str>, [title, notice, button]: [&str; 3]) -> String {
    let there = matches!(card.state, State::Open | State::Here);
    let line = |colour: &str, text: &str| format!("<br><font color=\"{colour}\">{}</font>", escape(text));
    let (word, last) = match card.state {
        State::Open => (Some("TXT_AVA_CARD_JOIN"), button),
        State::Here => (None, button),
        State::Full => (Some("TXT_AVA_CARD_FULL"), notice),
        State::Over => (Some("TXT_AVA_CARD_OVER"), notice),
    };
    let mut out = line(if there { title } else { notice }, &card.drop);
    for fact in &card.facts {
        out.push_str(&line(notice, fact));
    }
    let Some(word) = word.map(|w| loc.text(w)) else { return out };
    let shown = match key {
        _ if !there => word,
        Some(key) => format!("[ {word} ({key}) ]"),
        None => format!("[ {word} ]"),
    };
    out.push_str(&line(last, &shown));
    out
}

pub fn quick_join(fe: &mut FrontEnd, event: EventId) {
    let Some(card) = fe.ava.social.cards.get(&event) else { return };
    let record = card.event.clone();
    front::want_record(fe, record);
}

pub fn join_offered(fe: &mut FrontEnd, env: &mut FeEnv) -> bool {
    let free = fe.popups.stack.is_empty() && !fe.movie_queued();
    let Some(event) = fe.ava.session.chat.join().filter(|_| free) else { return false };
    super::close_entries(fe, env);
    fe.ava.session.chat.picked = None;
    fe.note(format!("chat: Quick Join's key: event {}", event.get()));
    quick_join(fe, event);
    true
}

pub fn own_event(fe: &FrontEnd, env: &FeEnv) -> Option<EventId> {
    let me = env.ridernet.me()?;
    let (cache, now) = (&*env.live_events.0, env.live_events.1);
    let mine = || cache.entries.iter().filter(|e| social::shareable(e, me.name.as_str(), now));
    let here = fe.friend_events.current.filter(|event| mine().any(|e| e.event == *event));
    here.or_else(|| mine().max_by_key(|e| e.ends_at).map(|e| e.event))
}

pub fn share_wait(fe: &FrontEnd) -> f64 {
    (fe.ava.social.share_from - fe.time).max(0.0)
}

pub fn wait_text(seconds: f64) -> String {
    let s = seconds.ceil().clamp(1.0, 3600.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

// PORT(choice): the event goes to the channel written to when that is Global or Friends, from anywhere else to Global,
// and only a Public one is shared, which every reader may enter. The console had no text chat; its custom events were
// found on the globe alone.
pub fn share(fe: &mut FrontEnd, env: &mut FeEnv) -> bool {
    match post(fe, env) {
        Ok(_) => true,
        Err(why) => {
            let now = fe.time;
            fe.ava.session.chat.notice(why, now);
            false
        }
    }
}

fn post(fe: &mut FrontEnd, env: &mut FeEnv) -> Result<EventId, String> {
    let social = &fe.ava.social;
    let on = fe.ava.session.chat.channels.current().map(|o| o.channel);
    let to = match on {
        Some(Channel::Friends) => Some(Address::Friends),
        _ if social.global => Some(Address::Global),
        _ if social.on && social.friends => Some(Address::Friends),
        _ => None,
    };
    let wait = share_wait(fe);
    let why = match (own_event(fe, env), to) {
        (_, None) => env.loc.text("TXT_AVA_RNCHAT_OFF"),
        (None, _) => env.loc.text("TXT_AVA_CARD_NONE"),
        (Some(_), _) if wait > 0.0 => env.loc.format("TXT_AVA_CARD_AGAIN", &[&wait_text(wait)]),
        (Some(event), Some(to)) => {
            fe.note(format!("chat: event {} shared", event.get()));
            fe.ava.social.out.push(Out::Say(SendRequest { to, say: Say::Event(event) }));
            return Ok(event);
        }
    };
    Err(why)
}

pub fn postable(fe: &FrontEnd, env: &FeEnv, event: EventId) -> bool {
    let social = &fe.ava.social;
    social.on && (social.global || social.friends) && own_event(fe, env) == Some(event)
}

pub fn post_from_screen(fe: &mut FrontEnd, env: &mut FeEnv) {
    match post(fe, env) {
        Ok(event) => fe.ava.social.posting = Some(event),
        Err(why) => front::tell(fe, why),
    }
}

pub fn posted(fe: &mut FrontEnd, loc: &mut Localization, why: Option<&str>) {
    if fe.ava.social.posting.take().is_some() {
        front::tell(fe, why.map_or_else(|| loc.text("TXT_AVA_CARD_POSTED"), str::to_string));
    }
}

pub fn invite(fe: &mut FrontEnd, event: EventId, who: &Person) {
    let to = Address::Whisper(MemberId::Entity(who.entity));
    fe.ava.social.out.push(Out::Say(SendRequest { to, say: Say::Event(event) }));
}
