use ssx_assets::career::DropType;
use ssx_ridernet_proto::liveevents::{
    EventData, EventId, EventSettings, Network, QueryEvent, ScoreId, SortOrder, WinCondition,
};
use ssx_ridernet_proto::online::OnlineError;
use ssx_ridernet_proto::public_events::{DropTotals, PublicPage, PublicPageAnswer, PublicTotals, PublicTotalsAnswer};
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{DropKey, Endpoint};

use super::{Focus, RETRY_S, SPRT, TOTALS_PERIOD_S};
use crate::game::liveevents::Message;
use crate::game::liveevents::cache::{Entry, EventCache, Frame, MAX_ENTRIES};
use crate::game::liveevents::drops::{Records, STATUS_CUSTOM, record};
use crate::game::notifications::Notifications;

fn class() -> Records {
    let mut c = Records::default();
    c.events.push(record(0x10, 0x110, DropType::Explore, 2, 0));
    c.events.push(record(0x40, 0x140, DropType::Campaign, 6, 0));
    for (key, ge_drop) in [(0x50, 0x150), (0x60, 0x160), (0x70, 0)] {
        c.events.push(record(key, ge_drop, DropType::Custom, 0, STATUS_CUSTOM));
    }
    c
}

fn id(event: u32) -> EventId {
    EventId::new(event).expect("an id")
}

pub(super) fn data(event: u32, track: u32, network: Network) -> EventData {
    EventData {
        event: id(event),
        name: "Stranger".into(),
        settings: EventSettings::default(),
        win: WinCondition { score: ScoreId::Time, sort: SortOrder::Ascending },
        track: DropKey(track),
        duration_ms: 3_600_000,
        ride_cost: 0,
        entry_fee: 100,
        unk_matt: 0,
        presentation: "default".into(),
        max_gear_level: 0,
        network,
        pool: 100,
        players: 1,
        ends_at: 5_000,
        countdown_speed: None,
        h2h_members: None,
    }
}

struct World {
    online: Scripted,
    cache: EventCache,
    drops: Records,
    messages: Vec<Message>,
}

impl World {
    fn new() -> Self {
        let cache = EventCache::default();
        let mut w = Self { online: Scripted::new(), cache, drops: class(), messages: Vec::new() };
        w.tick(1_000, 0.1);
        w.cache.answered = true;
        w
    }

    fn tick(&mut self, now: u32, dt: f32) {
        let notifications = Notifications::default();
        let mut f = Frame {
            online: &mut self.online,
            now,
            dt,
            clock_ms: 0,
            messages: &mut self.messages,
            notifications: &notifications,
            drops: &mut self.drops,
            executable: Default::default(),
        };
        self.cache.tick(&mut f);
    }

    fn page(&mut self, now: u32, events: Vec<EventData>, more: bool) {
        self.online.answer::<PublicPage>(&PublicPageAnswer { events, more }, 0).expect("the protocol's own checks");
        self.tick(now, 0.1);
        self.tick(now, 0.0);
    }

    fn asked(&self) -> Vec<(u32, Option<u32>)> {
        (0..self.online.sent().len())
            .filter_map(|i| self.online.sent_request::<PublicPage>(i))
            .map(|r| r.expect("reads"))
            .map(|r| (r.track.0, r.before.map(EventId::get)))
            .collect()
    }

    fn checked(&self) -> usize {
        (0..self.online.sent().len()).filter_map(|i| self.online.sent_request::<QueryEvent>(i)).count()
    }

    fn rows(&self, drop: u32) -> Vec<u32> {
        self.cache.public_rows(drop).iter().map(|(e, _)| e.get()).collect()
    }

    fn told(&mut self) -> usize {
        std::mem::take(&mut self.messages).iter().filter(|m| matches!(m, Message::PublicRows { .. })).count()
    }
}

fn walked(from: u32, to: u32, track: u32) -> Vec<EventData> {
    (to..=from).rev().map(|e| data(e, track, Network::Public)).collect()
}

#[test]
fn a_drop_s_pages_are_asked_as_its_list_is_walked() {
    let mut w = World::new();
    w.cache.answered = false;
    w.tick(1_000, 1.0);
    w.cache.open_public(0x50);
    w.tick(1_000, 1.0);
    assert!(w.asked().is_empty(), "not signed in");
    w.cache.answered = true;
    w.messages.clear();
    w.page(1_000, walked(100, 69, 0x50), true);
    assert_eq!(w.asked(), [(0x50, None)]);
    assert_eq!(w.told(), 1, "the screens are told once a page");
    assert_eq!(w.rows(0x50), (69..=100).rev().collect::<Vec<_>>());
    w.tick(1_000, 100.0);
    assert_eq!(w.asked().len(), 1);
    w.cache.focus_public(Focus::Event(id(75)));
    w.page(1_000, walked(68, 60, 0x50), false);
    assert_eq!(w.asked()[1..], [(0x50, Some(69))]);
    assert_eq!(w.rows(0x50).len(), 41);
    w.cache.open_public(0x60);
    w.cache.close_public();
    w.tick(1_000, 1.0);
    assert_eq!((w.asked().len(), w.rows(0x60).len(), w.cache.entries.len()), (2, 0, 41));
    assert_eq!(w.rows(0x50).len(), 41);
}

#[test]
fn a_failed_page_is_asked_again_later() {
    let mut w = World::new();
    w.cache.open_public(0x50);
    w.page(1_000, walked(100, 69, 0x50), true);
    w.cache.focus_public(Focus::End);
    for (n, wait) in [RETRY_S, 2.0 * RETRY_S, 4.0 * RETRY_S].into_iter().enumerate() {
        w.online.fail(PublicPage::PATH, OnlineError::TimedOut, 0);
        w.tick(1_000, 0.0);
        w.tick(1_000, 0.0);
        assert_eq!((w.asked().len(), w.rows(0x50).len()), (n + 2, 32));
        w.tick(1_000, wait - 0.5);
        assert_eq!(w.asked().len(), n + 2, "not before {wait} s");
        if n < 2 {
            w.tick(1_000, 0.0);
            w.cache.public.wait = 0.0;
        }
    }
    w.cache.open_public(0x50);
    w.page(1_000, walked(101, 70, 0x50), true);
    assert_eq!(w.asked().last(), Some(&(0x50, None)));
    assert_eq!(w.rows(0x50).len(), 33);
    w.cache.focus_public(Focus::End);
    w.page(1_000, walked(60, 50, 0x60), false);
    assert_eq!(w.rows(0x50).len(), 33);
}

#[test]
fn a_public_event_gets_its_drop() {
    let mut w = World::new();
    w.cache.open_public(0x50);
    w.page(1_000, walked(7, 7, 0x50), false);
    assert_eq!(w.cache.entries.len(), 1);
    let e = w.cache.get(id(7)).expect("held");
    assert!(e.drop.valid() && !e.public && !e.joined && e.passing());
    assert_eq!((e.unk_sprt, e.degs), (SPRT, 3));
    assert_eq!(w.cache.generated.parent(e.drop.key()), 0x50, "listed on its drop");
}

#[test]
fn a_held_event_follows_the_next_reading() {
    let mut w = World::new();
    w.cache.open_public(0x50);
    w.page(1_000, walked(8, 7, 0x50), false);
    let drop = w.cache.get(id(7)).expect("held").drop;
    let mut moved = data(7, 0x50, Network::Public);
    (moved.pool, moved.players) = (300, 3);
    w.cache.open_public(0x50);
    w.page(1_000, vec![moved], false);
    let e = w.cache.get(id(7)).expect("held");
    assert_eq!((e.pool, e.players, e.drop), (300, 3, drop));
    assert_eq!(w.checked(), 1);
    assert_eq!(w.rows(0x50), [7]);
}

#[test]
fn the_strangers_events_give_way_in_their_order() {
    let mut w = World::new();
    let walk = |w: &mut World, track, from: u32, pages: u32| {
        for p in 0..pages {
            let top = from - p * 32;
            w.page(1_000, walked(top, top - 31, track), true);
            w.cache.focus_public(Focus::Event(id(top - 31)));
        }
    };
    w.cache.open_public(0x60);
    walk(&mut w, 0x60, 20_000, 2);
    for (event, network) in [(1, Network::Friends), (2, Network::Public)] {
        let mut e = Entry::from_record(&data(event, 0x60, network));
        e.joined = event == 2;
        e.listed = event == 2;
        w.cache.entries.push(e);
    }
    let shown = w.cache.get(id(19_990)).expect("held").drop.key();
    w.cache.shown = shown;
    w.cache.open_public(0x50);
    walk(&mut w, 0x50, 10_000, 30);
    assert_eq!(w.cache.entries.len(), MAX_ENTRIES, "the last page took the last two places from 0x60");
    assert!(w.cache.get(id(19_937)).is_none() && w.cache.get(id(19_938)).is_none(), "its two oldest");
    assert!(w.cache.get(id(19_939)).is_some());
    walk(&mut w, 0x50, 10_000 - 960, 4);
    let left: Vec<u32> = w.cache.entries.iter().filter(|e| e.track.0 == 0x60).map(|e| e.event.get()).collect();
    assert_eq!(left, [19_990, 1, 2], "the shown one, the friend's, the entered one");
    assert_eq!(w.cache.entries.len(), MAX_ENTRIES);
    assert_eq!(w.rows(0x50).len(), 34 * 32, "every row stays");
    let gone = (w.rows(0x50).len() + 3 - MAX_ENTRIES) as u32;
    assert!(w.cache.get(id(10_000 - gone + 1)).is_none() && w.cache.get(id(10_000 - gone)).is_some(), "from the top");
    w.cache.focus_public(Focus::Event(id(10_000)));
    w.page(1_000, walked(10_000, 9_969, 0x50), true);
    assert_eq!(w.asked().last(), Some(&(0x50, None)));
    assert!(w.cache.get(id(10_000)).is_some_and(|e| e.drop.valid()));
    assert!(w.cache.get(id(10_000 - 34 * 32 + 1)).is_none());
    assert_eq!((w.cache.entries.len(), w.rows(0x50).len()), (MAX_ENTRIES, 34 * 32));
}

#[test]
fn a_cache_full_of_the_player_s_events_keeps_them() {
    let mut w = World::new();
    for event in 0..MAX_ENTRIES as u32 {
        w.cache.entries.push(Entry::from_record(&data(50_000 + event, 0x60, Network::Friends)));
    }
    w.cache.open_public(0x50);
    w.page(1_000, walked(7, 7, 0x50), false);
    assert_eq!((w.cache.entries.len(), w.rows(0x50)), (MAX_ENTRIES, vec![7]));
    w.tick(1_000, 1.0);
    assert_eq!(w.asked().len(), 1);
    w.cache.entries.truncate(10);
    w.online.answer::<PublicPage>(&PublicPageAnswer { events: walked(7, 7, 0x50), more: false }, 0).expect("fits");
    w.tick(1_000, RETRY_S);
    assert_eq!(w.asked().len(), 2);
}

#[test]
fn the_sums_are_asked_once_a_minute_and_counted() {
    let mut w = World::new();
    let sum = |events, players, pool| DropTotals { track: DropKey(0x50), events, players, pool };
    let sums = |w: &World| (0..w.online.sent().len()).filter_map(|i| w.online.sent_request::<PublicTotals>(i)).count();
    w.cache.shown = 0x50;
    w.online.answer::<PublicTotals>(&PublicTotalsAnswer { drops: vec![sum(40, 90, 7_000)] }, 0).expect("fits");
    w.tick(1_000, 0.1);
    w.tick(1_000, 0.0);
    assert_eq!((sums(&w), w.told()), (1, 1));
    let of = |w: &World| {
        let s = crate::game::liveevents::screen::sums::drop_sums(&w.cache, 0x50, true);
        (s.events, s.players, s.pool, s.joined)
    };
    assert_eq!(of(&w), (40, 90, 7_000, 0));
    w.cache.open_public(0x50);
    w.page(1_000, walked(100, 69, 0x50), true);
    assert_eq!(of(&w), (40, 90, 7_000, 0), "the loaded ones are among them");
    w.cache.entries[0].joined = true;
    w.cache.entries[1].players = 200;
    assert_eq!(of(&w), (40, 231, 7_000, 1));
    w.tick(1_000, TOTALS_PERIOD_S - 1.0);
    assert_eq!(sums(&w), 1);
    w.tick(1_000, 1.5);
    assert_eq!(sums(&w), 2);
}

#[test]
fn a_stranger_s_event_ends_in_silence() {
    let mut w = World::new();
    w.cache.open_public(0x50);
    w.page(1_000, walked(8, 7, 0x50), false);
    w.cache.entries.iter_mut().filter(|e| e.event == id(8)).for_each(|e| e.joined = true);
    w.messages.clear();
    w.tick(6_000, 0.0);
    assert!(w.cache.entries.is_empty() && w.rows(0x50).is_empty());
    let ended: Vec<u32> = w
        .messages
        .iter()
        .filter_map(|m| if let Message::Expired { event, .. } = m { Some(event.get()) } else { None })
        .collect();
    assert_eq!(ended, [8]);
}

fn browsing() -> World {
    let mut w = World::new();
    let sum = |track, events, players| DropTotals { track: DropKey(track), events, players, pool: 0 };
    let sums = PublicTotalsAnswer { drops: vec![sum(0x50, 40, 90), sum(0x60, 2, 500)] };
    w.online.answer::<PublicTotals>(&sums, 0).expect("fits");
    w.tick(1_000, 0.1);
    w.tick(1_000, 1.0);
    w
}

fn browsed(w: &mut World, events: Vec<EventData>, more: bool) {
    w.online.answer::<PublicPage>(&PublicPageAnswer { events, more }, 0).expect("the protocol's own checks");
    w.tick(1_000, 0.3);
    w.tick(1_000, 0.0);
}

#[test]
fn the_events_page_reads_the_strangers_events_of_every_drop() {
    use crate::game::fe::ava::events::open_count;
    let mut w = browsing();
    assert!(w.asked().is_empty(), "the page is not up");
    assert_eq!(open_count(&w.cache, 1_000), 42, "counted before they are read");
    w.cache.browse_public(true);
    browsed(&mut w, walked(202, 201, 0x60), false);
    w.tick(1_000, 0.0);
    assert_eq!(w.asked(), [(0x60, None)], "the next one a quarter second later");
    w.online.fail(PublicPage::PATH, OnlineError::TimedOut, 0);
    w.tick(1_000, 0.3);
    w.tick(1_000, 0.0);
    w.tick(1_000, RETRY_S - 0.5);
    assert_eq!(w.asked().len(), 2, "not before {RETRY_S} s");
    w.tick(1_000, 0.3);
    browsed(&mut w, walked(100, 69, 0x50), true);
    assert_eq!(w.asked()[1..], [(0x50, None), (0x50, None)]);
}

#[test]
fn the_events_page_reads_a_bounded_number() {
    use crate::game::fe::ava::events::{open_count, rows};
    let mut w = browsing();
    w.cache.open_public(0x50);
    w.cache.close_public();
    w.cache.browse_public(true);
    browsed(&mut w, walked(5_000, 4_969, 0x60), true);
    browsed(&mut w, walked(900, 869, 0x50), true);
    assert_eq!(w.rows(0x50).len(), 32);
    browsed(&mut w, walked(4_968, 4_967, 0x60), false);
    assert_eq!(w.asked(), [(0x60, None), (0x50, None), (0x60, Some(4_969))]);
    assert_eq!(rows(&w.cache, &|_| false, 1_000).len(), 66);
    for n in 0..6 {
        let top = 868 - n * 32;
        browsed(&mut w, walked(top, top - 31, 0x50), true);
    }
    assert_eq!((w.asked().len(), w.rows(0x50).len()), (9, 7 * 32));
    w.tick(1_000, 10.0);
    assert_eq!(w.asked().len(), 9, "258 events read");
    assert_eq!((rows(&w.cache, &|_| false, 1_000).len(), open_count(&w.cache, 1_000)), (256, 256));
    w.cache.browse_public(false);
    w.cache.renew_public();
    w.tick(1_000, 1.0);
    assert_eq!(w.asked().len(), 9);
}
