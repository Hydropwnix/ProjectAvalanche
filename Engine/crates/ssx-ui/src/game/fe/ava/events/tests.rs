use super::*;
use crate::game::liveevents::drops::DropHandle;

const NOW: u32 = 1_000;

fn entry(id: u32, public: bool, degs: u8, left: u32) -> Entry {
    let drop = DropHandle { collection: id, run_time: true, word: 1 };
    Entry { public, degs, drop, ends_at: NOW + left, ..Entry::new(EventId::new(id).unwrap()) }
}

fn listed(cache: &EventCache, friend_in: u32) -> Vec<(u32, Kind)> {
    let in_it = |e: EventId| e.get() == friend_in;
    rows(cache, &in_it, NOW).iter().map(|r| (r.entry.event.get(), r.kind)).collect()
}

#[test]
fn the_operators_then_the_friends_then_the_strangers_events_by_the_time_left() {
    let mut cache = EventCache::default();
    cache.entries = vec![
        entry(1, false, 3, 50),
        entry(2, false, 2, 900),
        entry(3, true, 2, 700),
        entry(4, false, 0, 100),
        entry(5, true, 2, 60),
        entry(6, false, 3, 10),
        entry(7, false, 3, 800),
    ];
    use Kind::{Friends, Official, Public};
    let want = [(5, Official), (3, Official), (4, Friends), (7, Friends), (2, Friends), (6, Public), (1, Public)];
    assert_eq!(listed(&cache, 7), want);
}

#[test]
fn an_event_over_or_without_a_drop_is_not_listed_and_the_list_is_bounded() {
    let mut cache = EventCache::default();
    cache.entries = vec![entry(1, true, 2, 0), Entry { drop: DropHandle::default(), ..entry(2, false, 0, 90) }];
    assert!(listed(&cache, 0).is_empty());
    cache.entries = (1..=1_024).map(|id| entry(id, id % 4 == 0, 3, 2_000 - id)).collect();
    let rows = listed(&cache, 0);
    assert_eq!(rows.len(), MAX_ROWS);
    assert!(rows.iter().all(|r| r.1 == Kind::Official), "the 256 of the operator come before the 768 strangers'");
}
