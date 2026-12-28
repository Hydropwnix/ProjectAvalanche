use std::collections::BTreeMap;

use ssx_ridernet_proto::association::MemberId;
use ssx_ridernet_proto::liveevents::{EventData, EventId, ScoreId};
use ssx_ridernet_proto::social::{Address, Person, Say, SendRequest};

use super::channels::Channel;
use super::rows::Row;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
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
    let state = match (over, card.full) {
        (true, _) => State::Over,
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

pub fn markup(loc: &mut Localization, card: &Card, title: &str, notice: &str, button: &str) -> String {
    let there = card.state == State::Open;
    let line = |colour: &str, text: &str| format!("<br><font color=\"{colour}\">{}</font>", escape(text));
    let (key, last) = match card.state {
        State::Open => ("TXT_AVA_CARD_JOIN", button),
        State::Full => ("TXT_AVA_CARD_FULL", notice),
        State::Over => ("TXT_AVA_CARD_OVER", notice),
    };
    let mut out = line(if there { title } else { notice }, &card.drop);
    for fact in &card.facts {
        out.push_str(&line(notice, fact));
    }
    let word = loc.text(key);
    out.push_str(&line(last, &if there { format!("[ {word} ]") } else { word }));
    out
}

pub fn quick_join(fe: &mut FrontEnd, event: EventId) {
    let Some(card) = fe.ava.social.cards.get(&event) else { return };
    let record = card.event.clone();
    front::want_record(fe, record);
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
