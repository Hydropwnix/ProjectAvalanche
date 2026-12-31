// PORT(choice): watching a Global Event without riding it (`ssx_ridernet_proto::spectate`). The console's game has no
// spectator: every player in an event's level rides it. A watcher takes the same way into the level (the drop screen,
// the equipment screen) but joins nothing and pays nothing: the join's request is `watchEvent`, the level's start is
// another, and it is renewed while the level lasts; the BigWorld session it then joins is a watcher's (the service
// offers it the event's riders and takes no stream from it).

use ssx_ridernet_proto::EntityId;
use ssx_ridernet_proto::liveevents::{BracketPlayer, EventId};
use ssx_ridernet_proto::online::{self, OnlineError, Pending, Status};
use ssx_ridernet_proto::spectate::{RENEW_SECS, RiderPlace, StopWatching, WatchEvent, WatchRequest, Watching};

use super::{LiveEvents, Message, Parts};

// PORT(choice): 2 s between two asks for another rider's place, as the service takes them (`WATCH_RATE`): a spectator
// that steps through the riders asks for the one it stays with.
const ANOTHER_RIDER_MS: u64 = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Join,
    Start,
    Renew,
}

#[derive(Debug, Default)]
pub struct Watch {
    /// The player watches the record's event (from the join's answer until the level is left).
    pub on: bool,
    /// The service ended the watching (the event is over or withdrawn, or it refused the level's start).
    pub ended: bool,
    /// The event's best riders, the best first (three at most; none of an event that hides its board).
    pub top: Vec<BracketPlayer>,
    pub players: u32,
    pub riding: u32,
    /// The watched rider's BigWorld record and where the watcher looks from (the ride's, each frame).
    pub rider: Option<u32>,
    pub reference: Option<[f32; 3]>,
    /// The watched rider's account (the ride's, each frame), the one last asked for, and the answer to it.
    pub account: Option<EntityId>,
    asked: Option<EntityId>,
    place: Option<RiderPlace>,
    request: Option<(Pending<WatchEvent>, Stage)>,
    sent_ms: u64,
}

impl Watch {
    pub(super) fn begun(on: bool) -> Watch {
        Watch { on, ..Watch::default() }
    }

    /// The place and the best result of the account's rider in the event; none without a completed run (or not told).
    pub fn result_of(&self, account: EntityId) -> Option<(u32, u32)> {
        self.place.filter(|p| p.account == account).map(|p| (p.place, p.score))
    }
}

impl LiveEvents {
    pub fn watch_join(&mut self, p: &mut Parts<'_>) {
        let Some(event) = self.event() else { return };
        self.watch = Watch::default();
        self.watch_send(p, event, Stage::Join);
        self.messages.push(Message::Busy(true));
    }

    fn watch_send(&mut self, p: &mut Parts<'_>, event: EventId, stage: Stage) {
        let rider = self.watch.account;
        self.watch.asked = rider;
        match online::send::<WatchEvent>(p.online, &WatchRequest { event, rider }) {
            Ok(pending) => self.watch.request = Some((pending, stage)),
            Err(e) => self.notes.push(format!("liveevents: watch ({stage:?}) not sent: {e}")),
        }
        self.watch.sent_ms = self.clock_ms;
    }

    pub(super) fn watch_start(&mut self, p: &mut Parts<'_>) {
        let Some(event) = self.event() else { return };
        self.watch_send(p, event, Stage::Start);
        if self.watch.request.is_none() {
            self.watch.ended = true;
            self.ready = true;
        }
        self.roster_copies = self.roster_copies.wrapping_add(1);
    }

    pub(super) fn watch_poll(&mut self, p: &mut Parts<'_>) {
        if let Some((pending, stage)) = self.watch.request
            && let Status::Ready(end) = pending.poll(p.online)
        {
            self.watch.request = None;
            self.watch_answer(p, stage, end);
        }
        let since = self.clock_ms.saturating_sub(self.watch.sent_ms);
        let another = self.watch.account.is_some() && self.watch.account != self.watch.asked;
        let due = since >= u64::from(RENEW_SECS) * 1000 || another && since >= ANOTHER_RIDER_MS;
        if self.watch.on
            && !self.watch.ended
            && self.watch.request.is_none()
            && due
            && self.in_event_level
            && let Some(event) = self.event()
        {
            self.watch_send(p, event, Stage::Renew);
        }
    }

    fn watch_answer(&mut self, p: &mut Parts<'_>, stage: Stage, end: Result<Watching, OnlineError>) {
        let w = &mut self.watch;
        if let Ok(state) = &end {
            w.place = state.rider;
        }
        match (stage, end) {
            (Stage::Join, end) => {
                self.messages.push(Message::Busy(false));
                let code = match end {
                    Ok(state) => {
                        (w.on, w.top, w.players, w.riding) = (true, state.top, state.players, state.riding);
                        self.notice = false;
                        0
                    }
                    Err(e) => {
                        self.notes.push(format!("liveevents: watch refused: {e}"));
                        self.create_state = 2;
                        // (the join's refusals as the equipment screen words them: a service without the request
                        // or an event that is not running is "invalid event")
                        match super::run::status(&e) {
                            0x001E_0800 => 3,
                            _ => 2,
                        }
                    }
                };
                self.messages.push(Message::JoinResult(code));
            }
            (Stage::Start, Ok(state)) => {
                (w.top, w.players, w.riding) = (state.top, state.players, state.riding);
                if let Some(r) = self.record.clone() {
                    p.values.set_bool(super::ui::HUD_LEADERBOARD_IS_ACTIVE, false);
                    p.values.set_bool(super::ui::LEADERBOARD_ENABLED, false);
                    self.bigworld_start(p, &r);
                }
                self.ready = true;
            }
            (Stage::Start, Err(e)) => {
                self.notes.push(format!("liveevents: watch refused at the level's start: {e}"));
                w.ended = true;
                self.ready = true;
            }
            (Stage::Renew, Ok(state)) => (w.top, w.players, w.riding) = (state.top, state.players, state.riding),
            (Stage::Renew, Err(OnlineError::Refused(a))) => {
                self.notes.push(format!("liveevents: the watching ended: {:#x}", a.code.blaze_code()));
                w.ended = true;
                self.bigworld_leave();
            }
            (Stage::Renew, Err(e)) => self.notes.push(format!("liveevents: watch not renewed: {e}")),
        }
    }

    /// The level's cleanup for a watcher: the watching is given up (the service ends its BigWorld session with it).
    pub(super) fn watch_cleanup(&mut self, p: &mut Parts<'_>) {
        if let Some(event) = self.event() {
            self.cache.no_completion.send::<StopWatching>(p.online, event, &mut self.notes);
        }
        self.watch.request = None;
        (self.watch.rider, self.watch.reference) = (None, None);
    }
}
