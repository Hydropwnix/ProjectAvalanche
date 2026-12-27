use std::collections::{BTreeSet, VecDeque};

use ssx_ridernet_proto::activityfeed::PostId;
use ssx_ridernet_proto::liveevents::EventId;

use super::{Data, KIND_PORT, Notifications, QUEUE_LIMIT, Record, word_is};

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq)]
pub enum Walked<'a> {
    Kept(&'a Record),
    Delete(PostId),
    Undeleted(&'a Record),
    Unlinked(&'a Record),
}

pub type Test<'a> = dyn FnMut(&Record) -> Result<bool, &'static str> + 'a;

pub fn asked(kind: u32, all: bool) -> bool {
    all || matches!(kind, 7 | 0xE | 0x10 | 0x14 | 0x17 | KIND_PORT)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Sentinel,
    Node(usize),
}

impl Notifications {
    pub fn queued(&self) -> &VecDeque<Record> {
        &self.queue
    }

    pub fn add(&mut self, mut r: Record, hidden: &BTreeSet<u64>) -> bool {
        r.head.id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        if hidden.contains(&r.sender) {
            return false;
        }
        if let (0xA, Data::LiveEvent { event }) = (r.head.kind, &r.data) {
            let event = *event;
            self.queue
                .retain(|q| !(q.head.kind == 0xA && matches!(q.data, Data::LiveEvent { event: e } if e == event)));
        }
        self.queue.push_back(r);
        self.queue.make_contiguous().sort_by_key(|q| q.time);
        if self.queue.len() == QUEUE_LIMIT {
            self.queue.pop_back();
        }
        true
    }

    pub fn cleanup(&mut self, gate: &mut Test<'_>, notes: &mut Vec<String>) {
        let mut at = At::Sentinel;
        while !self.queue.is_empty() {
            let e = match at {
                At::Sentinel => self.queue.len() - 1,
                At::Node(i) => i - 1,
            };
            let r = &self.queue[e];
            match gate(r) {
                Ok(true) => at = At::Node(e),
                Ok(false) => {
                    notes.push(format!("notification {} (type {:#x}) unlinked by 0x82459E20", r.head.id, r.head.kind));
                    self.queue.remove(e);
                    at = if e == 0 { At::Sentinel } else { At::Node(e - 1) };
                }
                Err(why) => {
                    notes.push(format!("notification {} (type {:#x}) kept untested: {why}", r.head.id, r.head.kind));
                    at = At::Node(e);
                }
            }
            if at == At::Node(0) {
                break;
            }
        }
    }

    pub fn mark_placed(&mut self) -> usize {
        let mut set = 0;
        for r in &mut self.queue {
            if let (0xF, Data::GeotagPlaced { marked, .. }) = (r.head.kind, &mut r.data) {
                *marked = true;
                set += 1;
            }
        }
        set
    }

    pub fn event_gone(&mut self, event: EventId, deletes: bool, step: &mut dyn FnMut(Walked<'_>)) -> usize {
        let id = event.get();
        let mut unlinked = 0;
        let mut i = 0;
        while i < self.queue.len() {
            let r = &self.queue[i];
            match word_is(r.word(), id) {
                Some(true) => {}
                Some(false) => {
                    i += 1;
                    continue;
                }
                // TODO(guess): a record whose word +0x348 its builder leaves partly or wholly unwritten is kept unless
                // a written byte already differs from the id (then it stays as on the console): types 0, 4, 6, 7, 0xC,
                // 0xD, 0xE, 0x10, 0x11, 0x13 … 0x17 write nothing there, type 0xF only the byte +0x348 (0 at
                // 0x824528F0, 1 from 0x82451B50), type 1 its body with the NUL through 0x82FEE5E0 (a body of one or
                // two bytes leaves the rest), and the port's notices have no word. The console built its records on
                // the builders' stacks, the constructor 0x82464E78 writes nothing past +0x340 (its last store
                // `std r11,0x340(r3)` at 0x82464F34), and the walk compares the word with no type test (`lwz` at
                // 0x8245372C / TU2 0x8241AE18), so it compared stack leftovers of earlier calls; not reachable
                // statically (tried: every builder's stores on the disc and in TU2, the constructor, type 0x13's copy
                // 0x824612C0 at 0x824541A8 of a stack item whose +0x28… no store writes); settled by a Xenia run of 3.02
                // reading node+0x350 at TU2 0x8241AE18 for a queued record of each such type.
                None => {
                    step(Walked::Kept(r));
                    i += 1;
                    continue;
                }
            }
            if deletes {
                match PostId::new(r.post).filter(|_| r.post_written()) {
                    Some(post) => step(Walked::Delete(post)),
                    // TODO(guess): a matched record whose builder never writes +0x320 (types 0xA and 0x18, from the
                    // fixed builders 0x824541E8 / 0x82454478: no store to +0x320 in either) is unlinked without a
                    // `deleteWallPosts`; the disc's and 1.02's walk sends that word whatever it holds (`lwz
                    // r4,0x328(r31)` at 0x82453744, then `bl 0x82452F18` at 0x82453748, no test of the id), for these
                    // records what their builder's stack held; settled by a Xenia run of the disc executable reading
                    // node+0x328 at 0x82453744 for a matched type-0xA and type-0x18 record.
                    None => step(Walked::Undeleted(r)),
                }
            }
            let Some(r) = self.queue.remove(i) else { break };
            step(Walked::Unlinked(&r));
            unlinked += 1;
        }
        unlinked
    }

    // PORT(choice): the service's removal of a custom event (its notice, or the port's check that found it gone) takes
    // the queued notifications of the event out at once instead of leaving them to the queue's cleanup 0x82459E20,
    // whose test 0x82459AF8 refuses a type 9 / 0xA without its cache entry or with 20 s or less left but which runs
    // only in the provider's update (0x825D5320: a provider loaded, a kind asked for, none shown), so a withdrawn
    // event's records hold none of the 24 places the add keeps (0x82453D40: the tail goes when a 25th comes); matched
    // by the type's own field, never by a raw word, and no `deleteWallPosts`: the friends' joined posts are theirs
    // (the service deletes only the caller's own). A result (0xB) stays: the service settles no withdrawn event, so a
    // queued result is of an event that ended and was settled, and the reconciliation's check answers a settled event
    // `INVALID_EVENT_ID` too, so a removal also comes for an event that ended. The console had no withdrawal.
    pub fn event_removed(&mut self, event: EventId) -> Vec<Record> {
        let names = |r: &Record| match (r.head.kind, &r.data) {
            (9, Data::Joined { event: e, .. }) => *e == event,
            (0xA, Data::LiveEvent { event: e }) => *e == event.get(),
            _ => false,
        };
        let (removed, kept): (VecDeque<Record>, VecDeque<Record>) =
            std::mem::take(&mut self.queue).into_iter().partition(names);
        self.queue = kept;
        removed.into()
    }

    pub fn count(&mut self, gate: &mut Test<'_>, notes: &mut Vec<String>) -> usize {
        self.cleanup(gate, notes);
        self.queue.len()
    }

    pub fn publish(
        &mut self,
        all: bool,
        gate: &mut Test<'_>,
        select: &mut Test<'_>,
        notes: &mut Vec<String>,
    ) -> Option<Record> {
        self.cleanup(gate, notes);
        let mut shown = None;
        for r in &self.queue {
            if !asked(r.head.kind, all) {
                continue;
            }
            match select(r) {
                Ok(true) => {
                    shown = Some(r.clone());
                    break;
                }
                Ok(false) => {}
                Err(why) => notes.push(format!("notification {} not selectable: {why}", r.head.id)),
            }
        }
        let shown = shown?;
        if let Some(head) = self.queue.pop_front()
            && head.head.id != shown.head.id
        {
            notes.push(format!(
                "notification {} (the head) unlinked by 0x82459EA8, {} shown",
                head.head.id, shown.head.id
            ));
        }
        Some(shown)
    }
}
