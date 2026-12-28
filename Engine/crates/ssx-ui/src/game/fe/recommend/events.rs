use ssx_ridernet_proto::liveevents::EventSetting;

use super::engine::{Candidate, Collector, Extra, Layout, Objects, kind, unit};
use super::feed::{self, Feed};
use crate::game::liveevents::cache::Entry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Maxima {
    // PORT(choice): the bank is the whole 64-bit balance (it has no cap, `Profile::add_credits`), so the fee's compare
    // (`cmpw` at 0x8246AEF4 and the kinds after it) gives the whole balance's answer; the console's +0x00 is a word,
    // `BILL` within 0 … 0x7FFFFFFF.
    pub bank: i64,
    pub players: u32,
    pub friends: u32,
    pub h2h: u32,
    pub pool: i64,
}

impl Maxima {
    pub fn of<'e>(bank: i64, entries: impl IntoIterator<Item = &'e Entry>) -> Self {
        // TODO(guess): 3.02's most head-to-head riders (row +0x08) start from 0, as the disc's row +0x08 does (`stw
        // r31,0x68(r1)` at 0x8246FB50). 3.02's caller TU2 0x824389D0 (`stwu r1,-0x670(r1)`) zeroes only +0x00, +0x04,
        // +0x0C and +0x10 (TU2 0x824389F0…0x82438A0C; no store to 0x68(r1) up to 0x82438B3C), and TU2 0x824365E0 starts
        // its unsigned maximum (`cmplw` at TU2 0x824366D8) from what +0x08 held (`lwz r10,0x8(r31)` at TU2 0x824366D4):
        // the word 0x608 below the sp of its callers TU2 0x82439368, 0x82439458 and 0x82439550, left by their calls
        // before it (TU2 0x824352B0, then 0x82434188). Their direct calls write that deep only in the memory manager
        // when an EASTL vector grows (the category heap's Malloc, vtable +0x14 and +0x30 at TU2 0x82371C6C /
        // 0x82371D08, and Free, +0x10 and +0x1C at TU2 0x8236E4E0 / 0x8236E538: virtual calls into the heap a category
        // is given at run time, "AddCategoryAllocator") or in its assert and out-of-memory paths (TU2 0x82850EC0,
        // 0x82373A40); 0x824352B0's tree also makes other virtual calls (TU2 0x824352F0, 0x82435310, 0x83117AF8,
        // 0x8311C1F4, 0x8311C218); without a growth the word is older still. It varies with the run, and a large
        // leftover takes kind 5's weight clamp(H2HM / row +0x08) to about 0; measure the word in Xenia at TU2
        // 0x824366D4.
        let mut row = Maxima { bank, ..Maxima::default() };
        for e in entries {
            row.pool = row.pool.max(e.pool);
            row.players = row.players.max(e.players);
            row.friends = row.friends.max(friends_kept(e));
            row.h2h = row.h2h.max(e.h2h_members);
        }
        row
    }
}

fn friends_kept(e: &Entry) -> u32 {
    u32::try_from(e.friends.len()).unwrap_or(u32::MAX)
}

fn first_friend(e: &Entry) -> u64 {
    e.friends.keys().next().map_or(0, |id| id.get())
}

fn single(v: u32) -> f32 {
    f64::from(v) as f32
}

pub fn candidate(layout: Layout, k: u32, row: &Maxima, e: &Entry) -> Option<Candidate> {
    if !e.drop.valid() || !layout.event_kinds().contains(&k) {
        return None;
    }
    if layout == Layout::Tu302 && (k == kind::HEAD_TO_HEAD) != e.settings.contains(EventSetting::HeadToHead) {
        return None;
    }
    let made = |score: f32, extra: Extra| Candidate { mode: 3, extra, ..Candidate::new(k, score, e.drop.key()) };
    let affordable = row.bank > i64::from(e.entry_fee);
    match k {
        kind::LARGEST_POT => (!e.joined && affordable && e.pool > 0 && row.pool > 0).then(|| {
            let score = unit((e.pool as f64) as f32 / (row.pool as f64) as f32);
            made(score, Extra::Pot { pool: e.pool })
        }),
        kind::MOST_USERS => (!e.joined && affordable && e.players != 0 && row.players != 0)
            .then(|| made(unit(single(e.players) / single(row.players)), Extra::Users { players: e.players })),
        kind::HEAD_TO_HEAD => (e.h2h_members != 0 && row.h2h != 0 && affordable).then(|| {
            let score = unit(single(e.h2h_members) / single(row.h2h));
            made(score, Extra::HeadToHead { members: e.h2h_members })
        }),
        kind::AFFORDABLE => (!e.joined && e.entry_fee == 0).then(|| made(0.0, Extra::Fee { fee: 0 })),
        kind::STANDING => (e.joined && row.friends != 0).then(|| {
            let author = if e.friends_competing != 0 { first_friend(e) } else { 0 };
            let score = unit(single(e.friends_competing) / single(row.friends));
            made(score, Extra::Standing { pool: e.pool, friends: e.friends_competing, author })
        }),
        kind::FRIENDS_JOINED => (!e.joined && affordable && friends_kept(e) > 0).then(|| {
            let score = if row.friends != 0 { unit(single(e.friends_competing) / single(row.friends)) } else { 0.0 };
            made(score, Extra::Joined { author: first_friend(e), friends: e.friends_competing })
        }),
        _ => None,
    }
}

pub fn global<'e>(
    src: &Feed<'_>,
    keys: &[u32],
    bank: i64,
    lookup: &dyn Fn(u32) -> Option<&'e Entry>,
    collector: &mut Collector,
    objects: &mut Objects,
) {
    feed::walk(src, keys, feed::FLAG_GLOBAL, &|_| None, collector, objects);
    let row = Maxima::of(bank, keys.iter().filter_map(|&k| lookup(k)));
    let layout = collector.layout();
    for &key in keys {
        let Some(e) = lookup(key) else { continue };
        let mut own = Collector::new(layout);
        for &k in layout.event_kinds() {
            if let Some(c) = candidate(layout, k, &row, e).and_then(|c| objects.make(c)) {
                own.add(c, objects);
            }
        }
        if let Some(best) = own.best() {
            collector.add(best.clone(), objects);
        }
    }
}
