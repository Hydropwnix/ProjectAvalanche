use std::collections::{BTreeMap, BTreeSet};

use ssx_assets::career::CareerDb;
use ssx_ridernet_proto::EntityId;
use ssx_ridernet_proto::liveevents::{EventSetting, Network};

use super::super::cache::{Entry, EventCache};
use super::super::drops::DropHandle;
use super::DropRecords;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sums {
    pub friends: BTreeSet<EntityId>,
    pub players: u32,
    pub pool: i64,
    pub events: u32,
    pub joined: u32,
    pub friends_competing: u32,
}

impl Sums {
    fn add(&mut self, e: &Entry, tu302: bool) {
        let heat = tu302 && e.settings.contains(EventSetting::HeadToHead);
        self.events = self.events.wrapping_add(1);
        self.friends_competing = self.friends_competing.wrapping_add(if heat { 0 } else { e.friends_competing });
        self.players = self.players.wrapping_add(if heat { e.h2h_members } else { e.players });
        if e.joined {
            self.joined = self.joined.wrapping_add(1);
        }
        self.pool = self.pool.wrapping_add(e.pool);
    }

    fn of(cache: &EventCache, tu302: bool, on: impl Fn(&Entry) -> bool, there: impl Fn(u32) -> bool) -> Self {
        let mut s = Sums::default();
        let mut public: BTreeMap<u32, Sums> = BTreeMap::new();
        for e in cache.entries.iter().filter(|e| e.drop.valid() && on(e)) {
            if e.degs == Network::Public as u8 {
                public.entry(e.track.0).or_default().add(e, tu302);
            } else {
                s.add(e, tu302);
            }
        }
        for (&drop, totals) in cache.public_totals().iter().filter(|(drop, _)| there(**drop)) {
            let held = public.entry(drop).or_default();
            held.events = held.events.max(totals.events);
            held.players = held.players.max(totals.players);
            held.pool = held.pool.max(totals.pool);
        }
        for p in public.values() {
            s.add_public(p);
        }
        s
    }

    // PORT(choice): the panels count every public custom event of a drop, by the sums the service tells (publicCustomTotals),
    // not only those the game has loaded; a number the held ones exceed (one made since the last sums) is theirs. What the
    // player joined and the friends competing are the held entries' alone: those events are always held. The console's
    // walks summed the cache's entries, which held every event it could show.
    fn add_public(&mut self, p: &Sums) {
        self.events = self.events.wrapping_add(p.events);
        self.players = self.players.wrapping_add(p.players);
        self.pool = self.pool.wrapping_add(p.pool);
        self.joined = self.joined.wrapping_add(p.joined);
        self.friends_competing = self.friends_competing.wrapping_add(p.friends_competing);
    }

    fn add_friends(&mut self, e: &Entry) {
        self.friends.extend(e.friends.keys().copied());
    }
}

pub fn peak_of(drops: &dyn DropRecords, career: &CareerDb, drop: &DropHandle) -> u32 {
    drops.record(drop.key()).map_or(0, |e| career.peak_and_range(e).0)
}

pub fn in_range(drops: &dyn DropRecords, career: &CareerDb, drop: &DropHandle, range: u32) -> bool {
    career.peak(peak_of(drops, career, drop)).is_some_and(|p| p.range == range)
}

pub fn drop_sums(cache: &EventCache, drop: u32, tu302: bool) -> Sums {
    if !cache.answered {
        return Sums::default();
    }
    Sums::of(cache, tu302, |e| cache.generated.parent(e.drop.key()) == drop, |d| d == drop)
}

pub fn range_sums(cache: &EventCache, drops: &dyn DropRecords, career: &CareerDb, range: u32, tu302: bool) -> Sums {
    if !cache.answered {
        return Sums::default();
    }
    let on = |e: &Entry| in_range(drops, career, &e.drop, range);
    let mut s = Sums::of(cache, tu302, on, |d| in_range(drops, career, &drops.lookup(d), range));
    for e in cache.entries.iter().filter(|e| e.drop.valid() && on(e)) {
        s.add_friends(e);
    }
    s
}

pub fn peak_sums(cache: &EventCache, drops: &dyn DropRecords, career: &CareerDb, peak: u32, tu302: bool) -> Sums {
    if !cache.answered {
        return Sums::default();
    }
    let on = |e: &Entry| peak_of(drops, career, &e.drop) == peak;
    let mut s = Sums::of(cache, tu302, on, |d| peak_of(drops, career, &drops.lookup(d)) == peak);
    for e in cache.entries.iter().filter(|e| e.drop.valid() && on(e)) {
        s.add_friends(e);
    }
    s
}

pub fn joined_entries(cache: &EventCache) -> i32 {
    if !cache.answered {
        return 0;
    }
    let n = cache.entries.iter().filter(|e| e.joined).fold(0u32, |n, _| n.wrapping_add(1));
    n as i32
}

pub fn node_icon(cache: &EventCache, drops: &dyn DropRecords, career: &CareerDb, key: u32) -> String {
    use super::super::cache::presentation::DEFAULT;
    if cache.answered {
        let default = super::super::cache::presentation::key(DEFAULT);
        for e in &cache.entries {
            if !e.drop.valid() || super::super::cache::presentation::key(&e.presentation) == default {
                continue;
            }
            let peak = peak_of(drops, career, &e.drop);
            let on = key == e.drop.key() || key == peak || career.peak(peak).is_some_and(|p| p.range == key);
            if let Some(images) = cache.presentations.get(&e.presentation).filter(|_| on) {
                return images.icon.clone();
            }
        }
    }
    cache.presentations.get(DEFAULT).map(|i| i.icon.clone()).unwrap_or_default()
}
