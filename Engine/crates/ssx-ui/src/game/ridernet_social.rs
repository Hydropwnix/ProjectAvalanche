pub mod glue;
#[cfg(test)]
mod tests;

use ssx_ridernet_proto::association::{
    AddUsersToList, FriendList, MemberId, UpdateListMembersRequest, UpdateListMembersResponse,
};
use ssx_ridernet_proto::blocks::{self, BlockRequest, Blocks};
use ssx_ridernet_proto::chat::{Muted, Reported};
use ssx_ridernet_proto::error::{ErrorCode, Refusal};
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::notifications::{Notification, SOCIAL_LINE, SOCIAL_LINE_REMOVED};
use ssx_ridernet_proto::online::{self, Online, OnlineError, Pending, Status};
use ssx_ridernet_proto::social::{
    Cards, CardsAnswer, CardsRequest, GlobalRoom, Open, OpenRequest, Opened, Person, Report, ReportRequest, Send,
    SendRequest, Sent, SocialLine, Whispers,
};
use ssx_ridernet_proto::{Empty, EntityId};

use super::notifications::{Lane, Notifications, Subscription};

const LINES: Lane = Lane { component: ssx_ridernet_proto::Component::LiveEvents, id: SOCIAL_LINE };
const REMOVED: Lane = Lane { component: ssx_ridernet_proto::Component::LiveEvents, id: SOCIAL_LINE_REMOVED };

// PORT(choice): 5 s doubling to 60 s, as the rooms' (`ridernet_chat`): a service that is down is asked at most once a
// minute. The console had no text chat.
const RETRY_S: (f64, f64) = (5.0, 60.0);
// PORT(choice): a minute. The console had no text chat.
const ROOM_AGAIN_S: f64 = 60.0;
// PORT(choice): 4, as the rooms' (`ridernet_chat`). The console had no text chat.
const MAX_UNDER_WAY: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Room(GlobalRoom),
    Closed,
    Line(SocialLine),
    Recent(SocialLine),
    Removed(u64),
    TooFast(u32),
    Busy(u32),
    Cooldown(u32),
    Muted(Muted),
    Off,
    NotReached,
    NoEvent,
    NotSent,
    Cards(Vec<EventId>, CardsAnswer),
    Blocks(Blocks),
    Blocked(Person),
    BlockFull,
    Unblocked(Person),
    BlockFailed,
    Asked(Person, Result<UpdateListMembersResponse, OnlineError>),
    Reported(Person),
    ReportGone,
    ReportLimit,
    ReportFailed,
}

enum BlockCall {
    Add(Pending<blocks::Add>),
    Remove(Pending<blocks::Remove>),
}

#[derive(Default)]
pub struct SocialChat {
    pub(crate) account: Option<EntityId>,
    open: Option<OpenRequest>,
    opening: Option<(OpenRequest, Pending<Open>)>,
    closing: Option<Pending<Open>>,
    stale: bool,
    retry_at: f64,
    wait: f64,
    connections: u64,
    sends: Vec<Pending<Send>>,
    reports: Vec<(Person, Pending<Report>)>,
    cards: Option<(Vec<EventId>, Pending<Cards>)>,
    blocks: Option<Pending<blocks::Read>>,
    blocks_read: bool,
    block_calls: Vec<(Person, BlockCall)>,
    asks: Vec<(Person, Pending<AddUsersToList>)>,
    lines: Option<Subscription>,
    removed: Option<Subscription>,
}

impl SocialChat {
    pub fn open(&self) -> bool {
        self.open.is_some()
    }

    pub fn again(&mut self) {
        self.stale = true;
    }

    pub fn frame(
        &mut self,
        online: &mut dyn Online,
        notifications: &Notifications,
        signed: bool,
        wanted: Option<OpenRequest>,
        clock: f64,
    ) -> Vec<Told> {
        let mut told = Vec::new();
        if self.lines.as_ref().is_none_or(|s| !s.holds()) {
            self.lines = Some(notifications.subscribe(LINES));
            self.removed = Some(notifications.subscribe(REMOVED));
        }
        while let Some(n) = self.lines.as_mut().and_then(Subscription::take) {
            if let Notification::SocialLine(line) = n
                && self.reads()
            {
                told.push(Told::Line(*line));
            }
        }
        while let Some(n) = self.removed.as_mut().and_then(Subscription::take) {
            if let Notification::SocialLineRemoved(line) = n {
                told.push(Told::Removed(line.line));
            }
        }
        self.take_opened(online, clock, &mut told);
        self.take_sent(online, clock, &mut told);
        self.take_blocks(online, &mut told);
        self.connection(notifications, clock);
        if !signed {
            self.blocks_read = false;
        } else if self.connections != 0 && !self.blocks_read && self.blocks.is_none() {
            self.blocks_read = true;
            self.blocks = online::send::<blocks::Read>(online, &Empty {}).ok();
        }
        self.ask(online, wanted, clock, &mut told);
        told
    }

    fn reads(&self) -> bool {
        self.open.is_some() || self.opening.is_some()
    }

    fn take_opened(&mut self, online: &mut dyn Online, clock: f64, told: &mut Vec<Told>) {
        if self.closing.as_ref().is_some_and(|p| ready(p.poll(online)).is_some()) {
            self.closing = None;
        }
        let Some((request, answer)) = self.opening.as_ref().and_then(|(r, p)| Some((*r, ready(p.poll(online))?)))
        else {
            return;
        };
        self.opening = None;
        match answer {
            Ok(Opened::In(recent)) => {
                (self.open, self.wait, self.retry_at) = (Some(request), 0.0, f64::INFINITY);
                if matches!(recent.room, GlobalRoom::Off | GlobalRoom::Full) {
                    self.retry_at = clock + ROOM_AGAIN_S;
                }
                told.push(Told::Room(recent.room));
                told.extend(recent.global.into_iter().chain(recent.friends).map(Told::Recent));
                return;
            }
            Err(OnlineError::Refused(e)) if e.code == ErrorCode::Refused(Refusal::NotFound) => {
                (self.open, self.retry_at) = (None, f64::INFINITY);
                told.push(Told::Closed);
                return;
            }
            Ok(Opened::Off) => {
                self.open = None;
                told.push(Told::Closed);
            }
            Ok(Opened::NoConnection) | Err(_) => {}
        }
        self.wait = if self.wait == 0.0 { RETRY_S.0 } else { (self.wait * 2.0).min(RETRY_S.1) };
        self.retry_at = clock + self.wait;
    }

    fn take_sent(&mut self, online: &mut dyn Online, clock: f64, told: &mut Vec<Told>) {
        let mut closed = false;
        self.sends.retain(|pending| {
            let Some(answer) = ready(pending.poll(online)) else { return true };
            told.push(match answer {
                Ok(Sent::Line(line)) => Told::Line(line),
                Ok(Sent::TooFast(ms)) => Told::TooFast(ms),
                Ok(Sent::RoomBusy(ms)) => Told::Busy(ms),
                Ok(Sent::Cooldown(ms)) => Told::Cooldown(ms),
                Ok(Sent::Muted(muted)) => Told::Muted(muted),
                Ok(Sent::Off) => {
                    closed = true;
                    Told::Off
                }
                Ok(Sent::NotReached) => Told::NotReached,
                Ok(Sent::NoEvent) => Told::NoEvent,
                Ok(Sent::NotOpen) => {
                    closed = true;
                    Told::NotSent
                }
                Err(_) => Told::NotSent,
            });
            false
        });
        if closed {
            (self.stale, self.retry_at) = (true, clock);
        }
        self.reports.retain(|(who, pending)| {
            let Some(answer) = ready(pending.poll(online)) else { return true };
            told.push(match answer {
                Ok(Reported::Kept) => Told::Reported(who.clone()),
                Ok(Reported::Gone) => Told::ReportGone,
                Ok(Reported::TooMany) => Told::ReportLimit,
                Err(_) => Told::ReportFailed,
            });
            false
        });
        self.asks.retain(|(who, pending)| {
            let Some(answer) = ready(pending.poll(online)) else { return true };
            told.push(Told::Asked(who.clone(), answer));
            false
        });
        if let Some(answer) = self.cards.as_ref().and_then(|(_, p)| ready(p.poll(online))) {
            let asked = self.cards.take().map(|(asked, _)| asked).unwrap_or_default();
            told.extend(answer.ok().map(|answer| Told::Cards(asked, answer)));
        }
    }

    fn take_blocks(&mut self, online: &mut dyn Online, told: &mut Vec<Told>) {
        if let Some(answer) = self.blocks.as_ref().and_then(|p| ready(p.poll(online))) {
            self.blocks = None;
            told.extend(answer.ok().map(Told::Blocks));
        }
        self.block_calls.retain(|(who, call)| {
            let (adds, answer) = match call {
                BlockCall::Add(p) => (true, ready(p.poll(online))),
                BlockCall::Remove(p) => (false, ready(p.poll(online))),
            };
            let Some(answer) = answer else { return true };
            match answer {
                Ok(list) => {
                    told.push(match (adds, list.full) {
                        (true, true) => Told::BlockFull,
                        (true, false) => Told::Blocked(who.clone()),
                        (false, _) => Told::Unblocked(who.clone()),
                    });
                    told.push(Told::Blocks(list));
                }
                Err(_) => told.push(Told::BlockFailed),
            }
            false
        });
    }

    fn connection(&mut self, notifications: &Notifications, clock: f64) {
        let connections = notifications.connections();
        if connections != self.connections {
            self.connections = connections;
            (self.open, self.stale, self.blocks_read) = (None, false, false);
            (self.wait, self.retry_at) = (0.0, clock);
        }
    }

    fn ask(&mut self, online: &mut dyn Online, wanted: Option<OpenRequest>, clock: f64, told: &mut Vec<Told>) {
        let Some(wanted) = wanted else {
            if let Some((_, pending)) = self.opening.take() {
                pending.cancel(online);
            }
            if self.open.take().is_some() {
                told.push(Told::Closed);
                let nothing = OpenRequest { global: false, friends: false, whispers: Whispers::Off };
                if let Some(before) = self.closing.take() {
                    before.cancel(online);
                }
                self.closing = online::send::<Open>(online, &nothing).ok();
            }
            (self.stale, self.wait) = (false, 0.0);
            self.retry_at = if self.retry_at.is_finite() { clock } else { self.retry_at };
            return;
        };
        if self.connections == 0 || self.opening.is_some() {
            return;
        }
        let changed = self.open.is_some_and(|open| open != wanted);
        if !(changed || self.stale && self.open.is_some() || clock >= self.retry_at) {
            return;
        }
        if let Ok(pending) = online::send::<Open>(online, &wanted) {
            (self.opening, self.stale) = (Some((wanted, pending)), false);
        }
    }

    pub fn say(&mut self, online: &mut dyn Online, request: &SendRequest) -> bool {
        if !self.open() || self.sends.len() >= MAX_UNDER_WAY {
            return false;
        }
        let sent = online::send::<Send>(online, request).ok();
        let taken = sent.is_some();
        self.sends.extend(sent);
        taken
    }

    pub fn report(&mut self, online: &mut dyn Online, request: &ReportRequest, who: Person) -> bool {
        if self.reports.len() >= MAX_UNDER_WAY {
            return false;
        }
        let sent = online::send::<Report>(online, request).ok();
        let taken = sent.is_some();
        self.reports.extend(sent.map(|pending| (who, pending)));
        taken
    }

    pub fn read_cards(&mut self, online: &mut dyn Online, events: Vec<EventId>) {
        if self.cards.is_none()
            && let Ok(pending) = online::send::<Cards>(online, &CardsRequest { events: events.clone() })
        {
            self.cards = Some((events, pending));
        }
    }

    pub fn befriend(&mut self, online: &mut dyn Online, who: Person) -> bool {
        if self.asks.len() >= MAX_UNDER_WAY || self.asks.iter().any(|(p, _)| p.entity == who.entity) {
            return false;
        }
        let members = vec![MemberId::Entity(who.entity)];
        let sent =
            online::send::<AddUsersToList>(online, &UpdateListMembersRequest { list: FriendList::Friends, members })
                .ok();
        let taken = sent.is_some();
        self.asks.extend(sent.map(|pending| (who, pending)));
        taken
    }

    pub fn block(&mut self, online: &mut dyn Online, who: Person, on: bool) -> bool {
        let under_way = |id: EntityId| self.block_calls.iter().any(|(p, _)| p.entity == id);
        if self.block_calls.len() >= MAX_UNDER_WAY || under_way(who.entity) {
            return false;
        }
        let request = BlockRequest { entity: who.entity };
        let call = if on {
            online::send::<blocks::Add>(online, &request).map(BlockCall::Add)
        } else {
            online::send::<blocks::Remove>(online, &request).map(BlockCall::Remove)
        };
        let taken = call.is_ok();
        self.block_calls.extend(call.ok().map(|call| (who, call)));
        taken
    }
}

fn ready<T>(status: Status<T>) -> Option<Result<T, OnlineError>> {
    match status {
        Status::Pending => None,
        Status::Ready(answer) => Some(answer),
    }
}
