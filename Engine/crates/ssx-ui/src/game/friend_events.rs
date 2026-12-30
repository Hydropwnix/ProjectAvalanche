use std::collections::BTreeMap;

use ssx_ridernet_proto::EntityId;
use ssx_ridernet_proto::friend_events::{EventReport, FriendEvents, Read, Report};
use ssx_ridernet_proto::liveevents::{EventData, EventId};
use ssx_ridernet_proto::online::{self, Online, Pending, Status};

// PORT(choice): 2 s, so moving over the drops of the drop screen, each with an event of its own, tells the last one
// alone; the console told no event.
pub const SETTLE_S: f32 = 2.0;
// PORT(choice): 60 s, the repair of a report the service lost (a restored database); the service ends a report itself
// with its connection and its event. The console told no event.
pub const REPEAT_S: f32 = 60.0;
// PORT(choice): 15 s, the service's rate for it being one every 2 s with a burst of 10; the console told no event.
pub const RETRY_S: f32 = 15.0;
// PORT(choice): 10 s, at one request each while such a screen is up and none else; the console read nothing of the kind.
pub const READ_S: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub me: EntityId,
    pub connection: u64,
}

#[derive(Default)]
pub struct Reporter {
    told: Option<(Session, EventReport)>,
    seen: Option<EventId>,
    held: f32,
    pending: Option<(Session, EventReport, Pending<Report>)>,
    age: f32,
    wait: f32,
}

impl Reporter {
    pub fn update(
        &mut self,
        dt: f32,
        online: &mut dyn Online,
        session: Option<Session>,
        shown: bool,
        current: Option<EventId>,
    ) -> Option<String> {
        let dt = dt.max(0.0);
        self.wait = (self.wait - dt).max(0.0);
        self.age += dt;
        self.held += dt;
        if self.seen != current {
            (self.seen, self.held) = (current, 0.0);
        }
        if let Some((sent_in, report, pending)) = self.pending.take() {
            match pending.poll(online) {
                Status::Pending => {
                    self.pending = Some((sent_in, report, pending));
                    return None;
                }
                Status::Ready(Ok(_)) => (self.told, self.age) = (Some((sent_in, report)), 0.0),
                Status::Ready(Err(e)) => {
                    (self.told, self.wait) = (None, RETRY_S);
                    return Some(format!("the player's event was not told: {e}"));
                }
            }
        }
        let session = session?;
        let told = self.told.filter(|(s, _)| *s == session).map(|(_, r)| r);
        let settled = self.held >= SETTLE_S;
        let event = match (shown, settled) {
            (false, _) => None,
            (true, true) => current,
            (true, false) => told.and_then(|r| r.event),
        };
        let report = EventReport { event, shown };
        let due = told != Some(report) || (event.is_some() && self.age >= REPEAT_S);
        if !due || self.wait > 0.0 {
            return None;
        }
        match online::send::<Report>(online, &report) {
            Ok(pending) => {
                self.pending = Some((session, report, pending));
                None
            }
            Err(e) => {
                self.wait = RETRY_S;
                Some(format!("the player's event was not told: {e}"))
            }
        }
    }
}

#[derive(Default)]
pub struct Reader {
    pub friends: BTreeMap<EntityId, Option<EventId>>,
    account: Option<EntityId>,
    pending: Option<(EntityId, Pending<Read>)>,
    timer: f32,
}

#[derive(Debug, Default)]
pub struct Told {
    pub changed: bool,
    pub events: Vec<EventData>,
    pub failed: Option<String>,
}

impl Reader {
    pub fn update(&mut self, dt: f32, online: &mut dyn Online, me: Option<EntityId>, wanted: bool) -> Told {
        let mut told = Told::default();
        let me = me.filter(|_| wanted);
        if self.account != me {
            told.changed = !self.friends.is_empty();
            self.friends.clear();
            (self.account, self.timer) = (me, 0.0);
        }
        self.timer -= dt.max(0.0);
        if let Some((asked_by, pending)) = self.pending.take() {
            match pending.poll(online) {
                Status::Pending => {
                    self.pending = Some((asked_by, pending));
                    return told;
                }
                Status::Ready(_) if me != Some(asked_by) => {}
                Status::Ready(Ok(answer)) => self.take(answer, &mut told),
                Status::Ready(Err(e)) => {
                    told.changed |= !self.friends.is_empty();
                    self.friends.clear();
                    told.failed = Some(format!("the friends' events were not read: {e}"));
                }
            }
        }
        let Some(me) = me else { return told };
        if self.timer <= 0.0 {
            self.timer = READ_S;
            match online::send::<Read>(online, &ssx_ridernet_proto::Empty {}) {
                Ok(pending) => self.pending = Some((me, pending)),
                Err(e) => told.failed = Some(format!("the friends' events were not asked: {e}")),
            }
        }
        told
    }

    fn take(&mut self, answer: FriendEvents, told: &mut Told) {
        let friends: BTreeMap<EntityId, Option<EventId>> = answer.friends.iter().map(|f| (f.friend, f.event)).collect();
        told.changed |= friends != self.friends;
        self.friends = friends;
        told.events = answer.events;
    }
}

#[derive(Default)]
pub struct FriendsIn {
    pub current: Option<EventId>,
    pub reporter: Reporter,
    pub reader: Reader,
}

impl FriendsIn {
    pub fn of(&self, id: u64) -> Option<Option<EventId>> {
        self.reader.friends.get(&EntityId::new(id)?).copied()
    }
}

// PORT(choice): in an event is from its drop screen on (the drop screen, the equipment and its inventory, the level
// with its results), not while the globe's highlight passes over its node; the console told no event.
pub fn current(live: &crate::game::liveevents::LiveEvents, fe: &crate::game::fe::FrontEnd) -> Option<EventId> {
    use crate::game::fe::frame_state::FrameState;
    use crate::game::fe::screens::id;
    if fe.game_mode != 3 || !live.shown {
        return None;
    }
    let level = matches!(fe.frame_state, FrameState::Loading | FrameState::Level);
    if !level && !matches!(fe.screen, id::GLOBAL_DROP | id::EQUIPMENT | id::EQUIPMENT_INVENTORY) {
        return None;
    }
    live.record.as_ref().map(|r| r.event)
}

#[cfg(test)]
mod tests;
