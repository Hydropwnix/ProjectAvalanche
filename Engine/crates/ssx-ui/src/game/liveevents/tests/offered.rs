use ssx_assets::career::DropType;
use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::liveevents::{EventData, EventId, Network, PublicEvents, QueryPublicEvents, ScoreId};
use ssx_ridernet_proto::testkit::Scripted;

use super::super::Message;
use super::super::cache::{EventCache, Frame};
use super::super::drops::{Records, STATUS_CUSTOM, record as drop_record};
use super::manager::record;
use crate::game::notifications::Notifications;

const CUSTOM: u32 = 0x300;
const NOW: u32 = 1_000;

struct World {
    online: Scripted,
    cache: EventCache,
    drops: Records,
    messages: Vec<Message>,
}

impl World {
    fn new() -> World {
        let mut drops = Records::explore(1..=3);
        drops.events.push(drop_record(CUSTOM, CUSTOM, DropType::Custom, 2, STATUS_CUSTOM));
        World { online: Scripted::new(), cache: EventCache::default(), drops, messages: Vec::new() }
    }

    fn tick(&mut self) {
        let notifications = Notifications::default();
        self.cache.tick(&mut Frame {
            online: &mut self.online,
            now: NOW,
            dt: 0.0,
            clock_ms: 0,
            messages: &mut self.messages,
            notifications: &notifications,
            drops: &mut self.drops,
            executable: Default::default(),
        });
    }

    fn offer(&mut self, events: Vec<EventData>) {
        self.cache.offer(events);
        self.tick();
    }

    fn drop_of(&self, event: u32) -> Option<bool> {
        self.cache.get(EventId::new(event).unwrap()).map(|e| e.drop.valid())
    }
}

fn custom(event: u32, network: Network) -> EventData {
    EventData { network, ..record(event, CUSTOM, ScoreId::Time, 0, 100, NOW + 600) }
}

#[test]
fn a_friends_custom_event_gets_its_drop_whatever_its_network() {
    let mut w = World::new();
    w.offer(vec![custom(7, Network::Friends)]);
    assert_eq!(w.drop_of(7), None, "nothing before the session's first public query was answered");
    w.cache.answered = true;
    let networks = [Network::Friends, Network::FriendsOfFriends, Network::Everyone];
    w.offer((7..).zip(networks).map(|(id, n)| custom(id, n)).collect());
    for (id, sprt) in [(7, 1), (8, 2), (9, 3)] {
        assert_eq!(w.drop_of(id), Some(true), "event {id} has a drop to open");
        assert_eq!(w.cache.get(EventId::new(id).unwrap()).unwrap().unk_sprt, sprt);
    }
    assert!(w.messages.contains(&Message::DataChanged), "the lists are told");
}

#[test]
fn a_links_event_waits_for_the_first_public_query() {
    let mut w = World::new();
    w.cache.open(Some(custom(7, Network::Public)));
    w.tick();
    assert_eq!((w.cache.opening(), w.drop_of(7)), (true, None));
    w.cache.answered = true;
    w.tick();
    assert_eq!((w.cache.opening(), w.drop_of(7)), (false, Some(true)));
    w.cache.open(Some(EventData { ends_at: NOW, ..custom(8, Network::Public) }));
    w.tick();
    assert_eq!((w.cache.opening(), w.drop_of(8)), (false, None), "an event that is over makes no entry");
}

#[test]
fn a_held_event_keeps_its_drop_and_takes_the_pot_and_the_riders() {
    let mut w = World::new();
    w.cache.answered = true;
    w.offer(vec![custom(7, Network::Friends)]);
    let before = w.cache.entries[0].drop;
    w.offer(vec![EventData { pool: 900, players: 4, ..custom(7, Network::Friends) }]);
    let e = &w.cache.entries[0];
    assert_eq!((w.cache.entries.len(), e.drop.key(), e.pool, e.players), (1, before.key(), 900, 4));
}

#[test]
fn an_official_event_takes_its_drops_node_and_never_anothers() {
    let mut w = World::new();
    w.cache.want([1, 2, 3].map(DropKey));
    let answer = PublicEvents { events: vec![record(20, 1, ScoreId::Time, 0, 0, NOW + 600)] };
    w.online.answer::<QueryPublicEvents>(&answer, 0).unwrap();
    w.cache.answered = true;
    let notifications = Notifications::default();
    for _ in 0..2 {
        w.cache.tick(&mut Frame {
            online: &mut w.online,
            now: NOW,
            dt: 0.1,
            clock_ms: 0,
            messages: &mut w.messages,
            notifications: &notifications,
            drops: &mut w.drops,
            executable: Default::default(),
        });
    }
    assert_eq!(w.drop_of(20), Some(true));
    let official = |id, track| record(id, track, ScoreId::Time, 0, 0, NOW + 600);
    w.offer(vec![official(21, 1), official(22, 2)]);
    assert_eq!((w.drop_of(21), w.drop_of(22)), (None, Some(true)));
    assert!(w.cache.get(EventId::new(22).unwrap()).unwrap().public && !w.cache.tracks.contains(&2));
}

#[test]
fn ended_removed_and_unknown_events_are_passed_over() {
    let mut w = World::new();
    w.cache.answered = true;
    w.cache.remove_event(EventId::new(7).unwrap(), &mut w.messages);
    let over = EventData { ends_at: NOW, ..custom(8, Network::Friends) };
    let nowhere = record(9, 0x999, ScoreId::Time, 0, 0, NOW + 600);
    w.offer(vec![custom(7, Network::Friends), over, nowhere]);
    assert!(w.cache.entries.is_empty());
}
