use std::collections::BTreeMap;

use ssx_ridernet_proto::error::{ErrorCode, Refusal};
use ssx_ridernet_proto::event_riders::{Riding, RidingNow, RidingRequest};
use ssx_ridernet_proto::liveevents::{EventId, MAX_EVENTS};
use ssx_ridernet_proto::online::{self, Online, OnlineError, Pending, Status};

use super::Told;
use crate::game::friend_events::Session;
use crate::game::liveevents::cache::QUERY_PERIOD_S;

// PORT(choice): 0.5 s, twice the pace of those pages (`cache/public/browse.rs`, 0.25 s), so a list that opens is asked
// for once or twice. The console read nothing of the kind.
pub const SETTLE_S: f32 = 0.5;
// PORT(choice): 4 and 10 s, one less than the service lets through (`liveevents.riding_rate`, burst 5, one in 10 s), so
// a player who opens list after list is not refused. The console read nothing of the kind.
const AT_ONCE: f32 = 4.0;
const ONE_MORE_S: f32 = 10.0;

pub struct ListReader {
    counts: BTreeMap<EventId, u32>,
    asked: Vec<EventId>,
    age: f32,
    session: Option<Session>,
    listed: Vec<EventId>,
    settled: f32,
    missing: bool,
    left: f32,
    pending: Option<Pending<Riding>>,
    without: bool,
}

impl Default for ListReader {
    fn default() -> Self {
        Self {
            counts: BTreeMap::new(),
            asked: Vec::new(),
            age: 0.0,
            session: None,
            listed: Vec::new(),
            settled: 0.0,
            missing: false,
            left: AT_ONCE,
            pending: None,
            without: false,
        }
    }
}

impl ListReader {
    pub fn of(&self, event: EventId) -> Option<u32> {
        self.counts.get(&event).copied()
    }

    pub fn update(
        &mut self,
        dt: f32,
        online: &mut dyn Online,
        session: Option<Session>,
        mut listed: Vec<EventId>,
    ) -> Told {
        let mut told = Told::default();
        let dt = dt.max(0.0);
        self.age = (self.age + dt).min(2.0 * QUERY_PERIOD_S);
        self.settled = (self.settled + dt).min(QUERY_PERIOD_S);
        self.left = (self.left + dt / ONE_MORE_S).min(AT_ONCE);
        if self.session != session {
            (self.session, self.without) = (session, false);
            if let Some(pending) = self.pending.take() {
                pending.cancel(online);
            }
            self.forget(&mut told);
        }
        listed.truncate(MAX_EVENTS);
        if session.is_none() {
            listed.clear();
        }
        if self.listed != listed {
            (self.listed, self.settled) = (listed, 0.0);
            self.compare();
        }
        if let Some(pending) = self.pending.take() {
            match pending.poll(online) {
                Status::Pending => self.pending = Some(pending),
                Status::Ready(answer) => self.take(answer, &mut told),
            }
        }
        if self.age >= QUERY_PERIOD_S && self.listed.is_empty() && self.pending.is_none() {
            self.forget(&mut told);
        }
        let due = self.missing || self.age >= QUERY_PERIOD_S;
        let may = !self.without && self.pending.is_none() && self.left >= 1.0;
        if due && may && !self.listed.is_empty() && self.settled >= SETTLE_S {
            (self.age, self.left) = (0.0, self.left - 1.0);
            self.asked = self.listed.clone();
            self.asked.sort_unstable();
            self.asked.dedup();
            self.missing = false;
            match online::send::<Riding>(online, &RidingRequest { events: self.asked.clone() }) {
                Ok(pending) => self.pending = Some(pending),
                Err(e) => told.failed = Some(format!("how many are at the events was not asked: {e}")),
            }
        }
        told
    }

    fn take(&mut self, answer: Result<RidingNow, OnlineError>, told: &mut Told) {
        let mut counts = BTreeMap::new();
        match answer {
            Ok(now) => {
                let asked = |e: &EventId| self.asked.binary_search(e).is_ok();
                counts.extend(now.events.iter().filter(|e| asked(&e.event)).map(|e| (e.event, e.count)));
            }
            Err(e) => {
                self.without = matches!(&e, OnlineError::Refused(a) if a.code == ErrorCode::Refused(Refusal::NotFound));
                told.failed = Some(format!("how many are at the events was not read: {e}"));
            }
        }
        told.changed |= self.counts != counts;
        self.counts = counts;
    }

    fn compare(&mut self) {
        self.missing = self.listed.iter().any(|e| self.asked.binary_search(e).is_err());
    }

    fn forget(&mut self, told: &mut Told) {
        told.changed |= !self.counts.is_empty();
        self.counts.clear();
        self.asked.clear();
        self.compare();
    }
}

#[cfg(test)]
pub(crate) mod tests;
