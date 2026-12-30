pub mod glue;
#[cfg(test)]
mod tests;

use ssx_ridernet_proto::Empty;
use ssx_ridernet_proto::chat::{
    Body, Enter, EnterRequest, Entered, Leave, Muted, Room, RoomLine, Send, SendRequest, Sent,
};
use ssx_ridernet_proto::error::{ErrorCode, Refusal};
use ssx_ridernet_proto::event_riders::{RiderNews, Riders};
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::notifications::{CHAT_LINE, CHAT_LINE_REMOVED, CHAT_RIDERS, Notification};
use ssx_ridernet_proto::online::{self, Online, OnlineError, Pending, Status};

use super::notifications::{Lane, Notifications, Subscription};

const LANES: [Lane; 3] = [
    Lane { component: ssx_ridernet_proto::Component::LiveEvents, id: CHAT_LINE },
    Lane { component: ssx_ridernet_proto::Component::LiveEvents, id: CHAT_LINE_REMOVED },
    Lane { component: ssx_ridernet_proto::Component::LiveEvents, id: CHAT_RIDERS },
];

// PORT(choice): 5 s doubling to 60 s: a service that is down or a chat that is full or switched off is asked at most
// once a minute, and the chat comes back within a minute of it. The console had no text chat here.
const RETRY_S: (f64, f64) = (5.0, 60.0);
// PORT(choice): 4: the service takes about a line a second of a player, so more under way means it does not answer.
// The console had no text chat here.
const MAX_UNDER_WAY: usize = 4;
// PORT(choice): 8: the service sends a room one in 10 s after a burst of 3, and an entry's answer comes within 10 s.
// The console had no text chat here.
const MAX_NEWS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Line(RoomLine),
    Removed(u64),
    TooFast(u32),
    Busy(u32),
    Muted(Muted),
    Off,
    Full,
    NotSent,
    Heat,
    Event,
    Here(Room, Riders),
    Changed { room: Room, joined: Riders, left: Riders },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub event: EventId,
    pub heat: Option<u32>,
}

#[derive(Default)]
pub struct RoomChat {
    room: Option<Room>,
    entering: Option<(Room, Pending<Enter>)>,
    leaving: Option<Pending<Leave>>,
    sends: Vec<Pending<Send>>,
    known: Option<EventId>,
    left_heat: Option<Room>,
    retry_at: f64,
    wait: f64,
    in_heat: bool,
    full: bool,
    connections: u64,
    news: Vec<RiderNews>,
    greeted: [Option<Room>; 2],
    pushed: Vec<Subscription>,
    pub layer: glue::Layer,
}

impl RoomChat {
    fn target(&self, place: Option<Place>) -> Option<Room> {
        let place = place?;
        let heat = Room { event: place.event, heat: place.heat };
        Some(if self.left_heat == Some(heat) { Room { event: place.event, heat: None } } else { heat })
    }

    pub fn open(&self) -> Option<EventId> {
        self.known
    }

    pub fn frame(
        &mut self,
        online: &mut dyn Online,
        notifications: &Notifications,
        place: Option<Place>,
        clock: f64,
    ) -> Vec<Heard> {
        let mut heard = Vec::new();
        if self.pushed.first().is_none_or(|s| !s.holds()) {
            self.pushed = LANES.iter().map(|&lane| notifications.subscribe(lane)).collect();
        }
        if self.known.is_some_and(|event| place.is_none_or(|p| p.event != event)) {
            self.known = None;
            self.greeted = [None; 2];
        }
        self.take_pushed(&mut heard);
        self.take_answers(online, clock, &mut heard);
        self.move_to(online, notifications, self.target(place), clock);
        heard
    }

    fn take_pushed(&mut self, heard: &mut Vec<Heard>) {
        while let Some(n) = self.next_pushed() {
            match n {
                Notification::ChatLine(line) if Some(line.room) == self.room || self.enters(line.room) => {
                    heard.push(Heard::Line(line));
                }
                Notification::ChatLineRemoved(line) => heard.push(Heard::Removed(line.line)),
                Notification::ChatRiders(told) if Some(told.room) == self.room => {
                    self.tell(told.room, told.news, heard);
                }
                Notification::ChatRiders(told) if self.enters(told.room) && self.news.len() < MAX_NEWS => {
                    self.news.push(told.news);
                }
                _ => {}
            }
        }
    }

    fn next_pushed(&mut self) -> Option<Notification> {
        let next = self.pushed.iter().enumerate().filter_map(|(i, s)| s.next_arrival().map(|a| (a, i))).min();
        next.and_then(|(_, i)| self.pushed.get_mut(i)).and_then(Subscription::take)
    }

    fn enters(&self, room: Room) -> bool {
        self.entering.as_ref().is_some_and(|(r, _)| *r == room)
    }

    fn tell(&mut self, room: Room, news: RiderNews, heard: &mut Vec<Heard>) {
        match news {
            RiderNews::Here(riders) => {
                if self.greeted[usize::from(room.heat.is_some())].replace(room) != Some(room) {
                    heard.push(Heard::Here(room, riders));
                }
            }
            RiderNews::Changed { joined, left } => heard.push(Heard::Changed { room, joined, left }),
        }
    }

    fn take_answers(&mut self, online: &mut dyn Online, clock: f64, heard: &mut Vec<Heard>) {
        if let Some((room, answer)) =
            self.entering.as_ref().and_then(|(room, pending)| Some((*room, ready(pending.poll(online))?)))
        {
            self.entering = None;
            self.entered(room, answer, clock, heard);
            self.news.clear();
        }
        if self.leaving.as_ref().is_some_and(|p| ready(p.poll(online)).is_some()) {
            self.leaving = None;
        }
        let mut lost = false;
        self.sends.retain(|pending| {
            let Some(answer) = ready(pending.poll(online)) else { return true };
            heard.push(match answer {
                Ok(Sent::Line(line)) => {
                    let Some(room) = self.room else { return false };
                    Heard::Line(RoomLine { room, line })
                }
                Ok(Sent::TooFast(wait)) => Heard::TooFast(wait),
                Ok(Sent::RoomBusy(wait)) => Heard::Busy(wait),
                Ok(Sent::Muted(muted)) => Heard::Muted(muted),
                Ok(Sent::Off) => Heard::Off,
                Ok(Sent::NotInRoom) => {
                    lost = true;
                    Heard::NotSent
                }
                Err(_) => Heard::NotSent,
            });
            false
        });
        if lost {
            self.room = None;
            self.retry_at = clock;
        }
    }

    fn entered(&mut self, room: Room, answer: Result<Entered, OnlineError>, clock: f64, heard: &mut Vec<Heard>) {
        match answer {
            Ok(Entered::In(lines)) => {
                self.room = Some(room);
                self.known = Some(room.event);
                (self.wait, self.full) = (0.0, false);
                let heat = room.heat.is_some();
                if std::mem::replace(&mut self.in_heat, heat) != heat {
                    heard.push(if heat { Heard::Heat } else { Heard::Event });
                }
                heard.extend(lines.into_iter().map(|line| Heard::Line(RoomLine { room, line })));
                for news in std::mem::take(&mut self.news) {
                    self.tell(room, news, heard);
                }
                return;
            }
            Ok(Entered::NotInRoom) if room.heat.is_some() => {
                self.left_heat = Some(room);
                return;
            }
            Ok(Entered::Full) => {
                if !std::mem::replace(&mut self.full, true) {
                    heard.push(Heard::Full);
                }
            }
            Ok(Entered::Off | Entered::NotInRoom) => self.known = None,
            Ok(Entered::NoConnection) => {}
            Err(OnlineError::Refused(e)) if e.code == ErrorCode::Refused(Refusal::NotFound) => {
                self.known = None;
                self.retry_at = f64::INFINITY;
                return;
            }
            Err(_) => {}
        }
        self.wait = if self.wait == 0.0 { RETRY_S.0 } else { (self.wait * 2.0).min(RETRY_S.1) };
        self.retry_at = clock + self.wait;
    }

    fn move_to(&mut self, online: &mut dyn Online, notifications: &Notifications, target: Option<Room>, clock: f64) {
        let connections = notifications.connections();
        if connections != self.connections {
            self.connections = connections;
            self.room = None;
            (self.wait, self.retry_at) = (0.0, clock);
        }
        let Some(target) = target else {
            let entering = self.entering.take().map(|(_, pending)| pending.cancel(online));
            if entering.is_some() || self.room.is_some() {
                self.leave(online);
            }
            (self.known, self.left_heat, self.full, self.in_heat) = (None, None, false, false);
            (self.wait, self.retry_at) = (0.0, if self.retry_at.is_finite() { clock } else { self.retry_at });
            return;
        };
        if self.room == Some(target) || self.entering.is_some() || clock < self.retry_at || self.connections == 0 {
            return;
        }
        if let Ok(pending) = online::send::<Enter>(online, &EnterRequest { room: target }) {
            self.news.clear();
            self.entering = Some((target, pending));
        }
    }

    fn leave(&mut self, online: &mut dyn Online) {
        self.room = None;
        if let Some(before) = self.leaving.take() {
            before.cancel(online);
        }
        self.leaving = online::send::<Leave>(online, &Empty {}).ok();
    }

    pub fn say(&mut self, online: &mut dyn Online, body: Body) -> bool {
        let Some(room) = self.room.filter(|_| self.sends.len() < MAX_UNDER_WAY) else { return false };
        let sent = online::send::<Send>(online, &SendRequest { room, body }).ok();
        let taken = sent.is_some();
        self.sends.extend(sent);
        taken
    }
}

fn ready<T>(status: Status<T>) -> Option<Result<T, OnlineError>> {
    match status {
        Status::Pending => None,
        Status::Ready(answer) => Some(answer),
    }
}
