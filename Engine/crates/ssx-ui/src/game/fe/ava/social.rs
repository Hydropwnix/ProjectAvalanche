use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ssx_ridernet_proto::EntityId;
use ssx_ridernet_proto::association::{ListMember, MemberId};
use ssx_ridernet_proto::liveevents::{EventData, EventId};
use ssx_ridernet_proto::social::{CardsAnswer, MAX_CARDS, Person, ReportRequest, SendRequest};

use super::session::chat::Line;
use super::session::chat::channels::Channel;

// PORT(choice): 100 each, as the ride's chat keeps (`session::chat::KEPT`), so a busy Global room pushes no whisper
// out. The console had no text chat.
const KEPT: usize = 100;
// PORT(choice): 15 s: a card's riders and its end are at most that old, and the drawer asks the service four times a
// minute at most. The console had no text chat.
const CARDS_AGAIN_S: f64 = 15.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Partner {
    pub member: MemberId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub number: u64,
    pub partner: Option<Person>,
    pub card: Option<EventId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub line: Line,
    pub info: Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub event: EventData,
    pub open: bool,
    pub full: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Say(SendRequest),
    Report(ReportRequest, Person),
    Block(Person, bool),
    Befriend(Person),
    Page(Person),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    pub global: u32,
    pub cards: u32,
    pub friends: u32,
    pub whispers: u32,
}

impl Unread {
    fn of(&mut self, channel: Channel) -> Option<&mut u32> {
        match channel {
            Channel::Global => Some(&mut self.global),
            Channel::Friends => Some(&mut self.friends),
            Channel::Whisper => Some(&mut self.whispers),
            Channel::Server | Channel::Event | Channel::Heat => None,
        }
    }

    pub fn seen(self, cards: bool) -> Unread {
        Unread { cards: if cards { self.cards } else { 0 }, ..self }
    }

    pub fn count(mut self, channel: Channel) -> u32 {
        let cards = if channel == Channel::Global { self.cards } else { 0 };
        self.of(channel).map_or(0, |n| n.saturating_add(cards))
    }

    pub fn total(self) -> u32 {
        [self.cards, self.friends, self.whispers].into_iter().fold(self.global, u32::saturating_add)
    }
}

#[derive(Default)]
pub struct Social {
    pub on: bool,
    pub global: bool,
    pub full: bool,
    pub friends: bool,
    pub whispers: bool,
    pub lines: VecDeque<Kept>,
    pub cards: BTreeMap<EventId, Card>,
    pub blocked: Vec<ListMember>,
    pub muted: BTreeSet<[u8; 8]>,
    pub asked: BTreeSet<EntityId>,
    pub partner: Option<Partner>,
    pub unread: Unread,
    pub share_from: f64,
    pub posting: Option<EventId>,
    pub out: Vec<Out>,
    cards_read: f64,
    pub sounded: f64,
}

pub fn account(key: [u8; 8]) -> Option<EntityId> {
    EntityId::new(u64::from_be_bytes(key))
}

impl Social {
    pub fn channels(&self) -> Vec<Channel> {
        let whispers = self.on && self.whispers && self.partner.is_some();
        [(self.global, Channel::Global), (self.on && self.friends, Channel::Friends), (whispers, Channel::Whisper)]
            .into_iter()
            .filter_map(|(there, channel)| there.then_some(channel))
            .collect()
    }

    pub fn keep(&mut self, mut kept: Kept) -> bool {
        let number = kept.info.number;
        let at = self.lines.iter().position(|k| k.info.number >= number).unwrap_or(self.lines.len());
        if self.lines.get(at).is_some_and(|k| k.info.number == number) {
            return false;
        }
        if let Some(before) = at.checked_sub(1).and_then(|i| self.lines.get(i)) {
            kept.line.at = kept.line.at.max(before.line.at);
        }
        if let Some(after) = self.lines.get(at) {
            kept.line.at = kept.line.at.min(after.line.at);
        }
        let channel = kept.line.channel;
        kept.line = kept.line.masked();
        self.lines.insert(at, kept);
        if self.lines.iter().filter(|k| k.line.channel == channel).count() > KEPT
            && let Some(oldest) = self.lines.iter().position(|k| k.line.channel == channel)
        {
            self.lines.remove(oldest);
        }
        self.forget_cards();
        true
    }

    pub fn remove(&mut self, number: u64) {
        self.lines.retain(|k| k.info.number != number);
        self.forget_cards();
    }

    pub fn leave_global(&mut self) {
        self.lines.retain(|k| k.line.channel != Some(Channel::Global));
        self.global = false;
        (self.unread.global, self.unread.cards) = (0, 0);
        self.forget_cards();
    }

    pub fn close(&mut self) {
        let (blocked, muted, asked) =
            (std::mem::take(&mut self.blocked), std::mem::take(&mut self.muted), std::mem::take(&mut self.asked));
        let (share_from, posting, out) = (self.share_from, self.posting, std::mem::take(&mut self.out));
        *self = Social { blocked, muted, asked, share_from, posting, out, ..Social::default() };
    }

    pub fn clear(&mut self) {
        *self = Social::default();
    }

    fn forget_cards(&mut self) {
        let lines = &self.lines;
        self.cards.retain(|event, _| lines.iter().any(|k| k.info.card == Some(*event)));
    }

    pub fn count_unread(&mut self, channel: Channel, card: bool) {
        if card && channel == Channel::Global {
            self.unread.cards = self.unread.cards.saturating_add(1);
            return;
        }
        if let Some(n) = self.unread.of(channel) {
            *n = n.saturating_add(1);
        }
    }

    pub fn read(&mut self, channel: Option<Channel>) -> bool {
        let before = self.unread;
        self.unread.whispers = 0;
        if channel == Some(Channel::Global) {
            self.unread.cards = 0;
        }
        if let Some(n) = channel.and_then(|c| self.unread.of(c)) {
            *n = 0;
        }
        self.unread != before
    }

    pub fn card(&mut self, event: EventData) {
        let full = self.cards.get(&event.event).is_some_and(|c| c.full);
        self.cards.insert(event.event, Card { event, open: true, full });
    }

    pub fn cards_due(&mut self, now: f64) -> Vec<EventId> {
        if (0.0..CARDS_AGAIN_S).contains(&(now - self.cards_read)) {
            return Vec::new();
        }
        let mut events: Vec<EventId> = Vec::new();
        for event in self.lines.iter().rev().filter_map(|k| k.info.card) {
            if events.len() < MAX_CARDS && !events.contains(&event) && self.cards.get(&event).is_some_and(|c| c.open) {
                events.push(event);
            }
        }
        if !events.is_empty() {
            self.cards_read = now;
        }
        events
    }

    pub fn cards_answered(&mut self, asked: &[EventId], answer: CardsAnswer) {
        for event in asked {
            if let Some(card) = self.cards.get_mut(event) {
                card.open = false;
            }
        }
        for event in answer.open {
            let id = event.event;
            if let Some(card) = self.cards.get_mut(&id) {
                *card = Card { event, open: true, full: answer.full.contains(&id) };
            }
        }
    }

    pub fn blocks(&self, id: EntityId) -> bool {
        self.blocked.iter().any(|m| m.entity == id)
    }

    pub fn hides(&self, key: &[u8; 8]) -> bool {
        self.muted.contains(key) || !self.blocked.is_empty() && account(*key).is_some_and(|id| self.blocks(id))
    }

    pub fn toggle_mute(&mut self, key: [u8; 8]) -> bool {
        let muted = !self.muted.remove(&key);
        if muted {
            self.muted.insert(key);
        }
        muted
    }
}

pub fn shareable(e: &crate::game::liveevents::cache::Entry, me: &str, now: u32) -> bool {
    e.name == me && e.open_to_all() && now < e.ends_at
}

#[cfg(test)]
pub(crate) mod tests;
