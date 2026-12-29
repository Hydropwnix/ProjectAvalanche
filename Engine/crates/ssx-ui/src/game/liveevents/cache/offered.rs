use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::liveevents::{EventData, EventId, Network};
use ssx_ridernet_proto::notifications::EventInfo;

use super::super::drops::STATUS_CUSTOM;
use super::{Entry, EventCache, Frame, fill};

const MAX_OFFERED: usize = ssx_ridernet_proto::association::MAX_FRIENDS;

const MAX_ELSEWHERE: usize = 4 * MAX_OFFERED;

// PORT(choice): DEGS + 1, the longest chain of friendships the event's own setting lets in (0 friends: 1, 1 friends of
// friends: 2, 2 everyone connected: 3), and 1 for an event open to more than those: the service answered that the
// player may enter it and names no chain, and with the longest one the player's own joined post reaches no friend the
// setting would not. The console counted the chain along the joined posts (0x82416E40: 0 the creator's own, each
// reader one more) and compares SPRT <= DEGS + 1 (0x82416318…0x8241631C).
fn sprt(network: Network) -> u32 {
    match network as u32 {
        degs @ 0..=2 => degs + 1,
        _ => 1,
    }
}

impl EventCache {
    pub fn offer(&mut self, events: Vec<EventData>) {
        self.offered = events;
        self.offered.truncate(MAX_OFFERED);
    }

    pub fn open(&mut self, event: Option<EventData>) {
        self.opened = event;
    }

    pub fn without_drop(&self, event: EventId) -> Option<(DropKey, u32)> {
        self.elsewhere.get(&event).copied()
    }

    pub fn opening(&self) -> bool {
        self.opened.is_some()
    }

    pub fn unposted(&self) -> bool {
        self.dirty || self.resubscribe
    }

    pub(super) fn take_offered(&mut self, f: &mut Frame<'_>) {
        if !self.answered {
            self.offered.clear();
            return;
        }
        for d in std::mem::take(&mut self.offered).into_iter().chain(self.opened.take()) {
            if self.was_removed(d.event) || d.ends_at <= f.now {
                continue;
            }
            let held = self.entries.iter().position(|e| e.event == d.event);
            if let Some(e) = held.and_then(|i| self.entries.get(i)).filter(|e| e.drop.valid()) {
                if (e.pool, e.players, e.h2h_members) != (d.pool, d.players, d.h2h_members.unwrap_or(0)) {
                    let info =
                        EventInfo { event: d.event, pool: d.pool, players: d.players, h2h_members: d.h2h_members };
                    self.info_updated(info, f.messages);
                }
                continue;
            }
            let source = f.drops.lookup(d.track.0);
            if !source.valid() {
                self.elsewhere.retain(|_, (_, ends_at)| f.now < *ends_at);
                if self.elsewhere.len() < MAX_ELSEWHERE {
                    self.elsewhere.insert(d.event, (d.track, d.ends_at));
                }
                continue;
            }
            self.elsewhere.remove(&d.event);
            let custom = f.drops.record(source.collection).is_some_and(|r| r.custom_status == STATUS_CUSTOM);
            if !custom && !self.has_node(d.track.0) {
                continue;
            }
            let i = match held {
                Some(i) => i,
                None if self.room(d.event) => {
                    self.entries.push(Entry::new(d.event));
                    self.entries.len() - 1
                }
                None => continue,
            };
            self.dirty = true;
            if !custom {
                self.tracks.remove(&d.track.0);
            }
            let (entries, mut g) = self.split();
            if let Some(e) = entries.get_mut(i) {
                e.public = !custom;
                e.unk_sprt = sprt(d.network);
                fill::fill(&mut g, e, f, &d);
            }
        }
    }

    fn has_node(&self, track: u32) -> bool {
        !self.built || self.map.contains_key(&track)
    }
}
