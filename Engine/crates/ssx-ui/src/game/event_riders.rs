pub mod glue;
pub mod line;
pub mod list;
pub mod roster;
pub mod said;

use ssx_ridernet_proto::chat::Room;
use ssx_ridernet_proto::error::{ErrorCode, Refusal};
use ssx_ridernet_proto::event_riders::{Read, RidersNow, RidersRequest};
use ssx_ridernet_proto::online::{self, Online, OnlineError, Pending, Status};

use super::friend_events::Session;

// PORT(choice): 10 s, as the friends' events beside it, at one request each while such a screen is up and none else;
// the console read nothing of the kind.
pub const READ_S: f32 = 10.0;
// PORT(choice): 0.5 s, so passing over the drops of the drop screen, each with an event of its own, asks for the last
// alone; 2 s between two reads, the service's own rate. The console read nothing of the kind.
pub const SETTLE_S: f32 = 0.5;
pub const LEAST_S: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub room: Room,
    pub names: bool,
}

#[derive(Default)]
pub struct Reader {
    now: Option<(Room, RidersNow)>,
    session: Option<Session>,
    wanted: Option<Wanted>,
    pending: Option<(Wanted, Pending<Read>)>,
    timer: f32,
    since: f32,
    without: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub changed: bool,
    pub failed: Option<String>,
}

impl Reader {
    pub fn of(&self, room: Room) -> Option<&RidersNow> {
        self.now.as_ref().filter(|(r, _)| *r == room).map(|(_, now)| now)
    }

    pub fn stale(&mut self) {
        self.timer = self.timer.min(LEAST_S - self.since);
    }

    pub fn update(
        &mut self,
        dt: f32,
        online: &mut dyn Online,
        session: Option<Session>,
        wanted: Option<Wanted>,
    ) -> Told {
        let mut told = Told::default();
        let dt = dt.max(0.0);
        self.timer -= dt;
        self.since = (self.since + dt).min(READ_S);
        let wanted = wanted.filter(|_| session.is_some());
        if self.session != session {
            (self.session, self.without) = (session, false);
            self.drop_answer(&mut told);
            self.wanted = None;
        }
        if self.wanted != wanted {
            if self.wanted.map(|w| w.room) != wanted.map(|w| w.room) {
                self.drop_answer(&mut told);
                self.timer = if self.wanted.is_some() { SETTLE_S } else { (LEAST_S - self.since).max(0.0) };
            } else {
                self.stale();
            }
            self.wanted = wanted;
        }
        if let Some((asked, pending)) = self.pending.take() {
            match pending.poll(online) {
                Status::Pending if self.wanted.is_some_and(|w| w.room == asked.room) => {
                    self.pending = Some((asked, pending));
                    return told;
                }
                Status::Pending => pending.cancel(online),
                Status::Ready(answer) if self.wanted.is_some_and(|w| w.room == asked.room) => {
                    self.take(asked.room, answer, &mut told);
                }
                Status::Ready(_) => {}
            }
        }
        let Some(wanted) = self.wanted.filter(|_| !self.without) else { return told };
        if self.timer <= 0.0 {
            (self.timer, self.since) = (READ_S, 0.0);
            match online::send::<Read>(online, &RidersRequest { room: wanted.room, names: wanted.names }) {
                Ok(pending) => self.pending = Some((wanted, pending)),
                Err(e) => told.failed = Some(format!("who is at the event was not asked: {e}")),
            }
        }
        told
    }

    fn take(&mut self, room: Room, answer: Result<RidersNow, OnlineError>, told: &mut Told) {
        match answer {
            Ok(now) => {
                let now = Some((room, now));
                told.changed |= self.now != now;
                self.now = now;
            }
            Err(e) => {
                self.without = matches!(&e, OnlineError::Refused(a) if a.code == ErrorCode::Refused(Refusal::NotFound));
                self.drop_answer(told);
                told.failed = Some(format!("who is at the event was not read: {e}"));
            }
        }
    }

    fn drop_answer(&mut self, told: &mut Told) {
        told.changed |= self.now.take().is_some();
    }
}

#[cfg(test)]
pub(crate) mod tests;
