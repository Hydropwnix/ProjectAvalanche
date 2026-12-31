//! BigWorld's session (component 0x0801): the live event's player streams, the 0x10C8-byte manager the live event's
//! start makes (0x82422760 → 0x824B57A0 → 0x828A00A8) and its state machine 0x828A0108 (states 0 to 5), as
//! `Docs/research/ridernet/r12e-x36-bigworld-player-streams.md` §1 decodes them; the players it is told of become the
//! replication owner's records ([`records`]).
//!
//! The session joins with the event and the `BIGD` block, keeps the server's clock (`TIME` and half the round trip),
//! sends its position packets every `SEND` period, asks for interesting players every 3.0 s, sends the heartbeat and
//! `ping` every `KEEP` seconds and leaves on teardown. Each frame it first drains the datagrams the relay sent.

pub mod records;
pub mod spawner;

#[cfg(test)]
mod tests;

use std::net::SocketAddrV4;

use ssx_ridernet_proto::Component;
use ssx_ridernet_proto::bigworld::envelope::{ClientChannel, Received};
use ssx_ridernet_proto::bigworld::packet::{self, Kind};
use ssx_ridernet_proto::bigworld::{
    Bigd, Datagrams, FLAG_HEAD_TO_HEAD, InterestingPlayersRequest, Join, JoinRequest, JoinResponse, Leave, Ping,
    PingResponse, PlayerStreamsRequest, RejectInterestingPlayer, RejectRequest, RequestInterestingPlayers,
    SEND_STREAMS, SessionRequest, StreamMask, UpdatePlayerStreams,
};
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::notifications::Notification;
use ssx_ridernet_proto::online::{self, Online, OnlineError, Pending, RequestId, Status};
use ssx_ridernet_proto::useridentification::ExtendedData;

use crate::game::friends::Friends;
use crate::game::notifications::{Lane, Notifications, Subscription};

/// Notification 0x65 `NotifyInterestingPlayer` (the name switch 0x82AF7B68; the handler 0x8289F5F8, installed on the
/// component by the manager's constructor at 0x8289FA38).
pub const LANE: Lane = Lane { component: Component::BigWorld, id: 0x65 };

/// A refused join's wait before the next (0x8289FF1C: the deadline `now + 5000` at manager+0x10BC, read by state 4 at
/// 0x828A0258…0x828A0274).
pub const RETRY_MS: u32 = 5000;
/// Command 3's period, seconds (`[0x82101AD0]` = 3.0, 0x828A043C).
pub const INTEREST_PERIOD_S: f32 = 3.0;
/// The datagrams one tick takes at most: the counter starts at 100 and the loop leaves when its decrement reaches 0
/// (0x828A0284 `li r30,0x64`, 0x828A0288 `subic.`, 0x828A028C `beq`), so 99 are taken.
pub const DRAIN: usize = 99;
/// The constructor's send configuration before a join answer: MINR 10 000 s (`[0x8202CB4C]`, 0x8289F970), MAXR 10 001 s
/// (`[0x82101B88]`, 0x8289F988) and KEEP 600 s (`[0x820231F4]`, 0x8289F994).
pub const DEFAULT_MIN_PERIOD: f32 = 10_000.0;
pub const DEFAULT_MAX_PERIOD: f32 = 10_001.0;
pub const DEFAULT_KEEP: f32 = 600.0;

/// The states of manager+0x1068 (0x828A0124: any above 5 does nothing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 0: the join is sent (0x828A0148…0x828A0238).
    Join = 0,
    /// 1: the join's answer is waited for; its handler 0x8289FAA0 sets 2 or 4.
    Joining = 1,
    /// 2: the main loop (0x828A0284).
    Running = 2,
    /// 3: the leave (0x828A0518), set by the manager's slot +0x10 (0x8289ECB0).
    Leaving = 3,
    /// 4: the wait for the retry (0x828A0258).
    Retry = 4,
    /// 5: done (0x828A0590).
    Left = 5,
}

/// The quantiser at manager+0x1064 (filled by 0x8289E8C0 from `HASH`): the base, the bits and the shift.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quantiser {
    pub base: f32,
    pub bits: i32,
    pub shift: i32,
}

impl Quantiser {
    /// The packed position of `p` (0x8289EF20…0x8289EF6C, 0x828A0370…0x828A03E8).
    pub fn pack(&self, p: [f32; 3]) -> u32 {
        packet::pack_position(p, self.base, self.bits, self.shift)
    }
}

/// The local rider's side of one tick: its position (the provider's slot +0x0C, 0x824B5630) and its two records (slot
/// +0x08, 0x824B63B0: index 0 `POSI`, index 1 `GMPY`; an empty one where the record object has none, 0x824B6420).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub position: [f32; 3],
    pub posi: Vec<u8>,
    pub gmpy: Vec<u8>,
}

/// What one tick works with.
pub struct Step<'a> {
    pub online: &'a mut dyn Online,
    pub datagrams: &'a mut dyn Datagrams,
    /// The millisecond tick (`0x830475B0`), wrapping as the console's u32 does.
    pub now: u32,
    /// The frame's seconds (the state machine's argument).
    pub dt: f32,
    /// The local rider, while the level has one.
    pub local: Option<&'a Local>,
    /// The friend list and the UserManager's users (the join answer's walk).
    pub directory: &'a dyn Directory,
}

/// Datagrams and packets the session refused, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    /// Datagrams the channel refused (not the relay's, not this session's, replayed, malformed).
    pub datagrams: u64,
    /// Packets the validator 0x828A08F8 refused, or a type 0 it drops (0x828A02E4).
    pub packets: u64,
}

/// The session (the 0x10C8-byte manager; 3.02's 0x10E8 with the heat's uid set +0x10CC and the byte +0x10E0).
pub struct Session {
    /// +0x1068.
    pub state: State,
    /// +0x104C: the live event (`*(session+0x234)`).
    pub event: EventId,
    /// The `BIGD` block at `GhostController+0x190`, the join's `DATA`.
    pub bigd: Bigd,
    /// 3.02's +0x10E0: the head-to-head session (the heat manager's H2H flag and bit 0x20000 of its event word).
    pub head_to_head: bool,
    join: Option<(Pending<Join>, u32)>,
    /// +0x10BC.
    retry_at: u32,
    /// +0x1098: the stream id the join answer gave (0 before).
    pub player: u32,
    channel: Option<ClientChannel>,
    /// +0x106C, +0x1070, +0x1088, +0x1090: the clocks (§1.4 and the ping answer 0x8289FF40).
    sample_ms: u32,
    local_base: u32,
    stream_base: u64,
    join_base: u64,
    pub quantiser: Quantiser,
    /// +0x10A8, +0x10AC, +0x10B0, +0x10B4, +0x10C0.
    pub min_period: f32,
    pub max_period: f32,
    pub period: f32,
    pub keep: f32,
    pub flags: u32,
    /// +0x109C, +0x10A0, +0x10A4.
    send_timer: f32,
    interest_timer: f32,
    ping_timer: f32,
    /// +0x10C4 (1 from the constructor; the ghost manager writes it each frame, slot +0x1C 0x828A0BC0) and +0x10C5 (the
    /// pause: slots +0x20 / +0x24, 0x828A0BE0 / 0x828A0BF0).
    enabled: bool,
    paused: bool,
    /// +0x58: `{u64 user, u32 stream id}` of the friends in this event (0x8289F700), which the stream predicate reads.
    friends: Vec<(u64, u32)>,
    /// The interface at +0x28 is among the UserManager's listeners (0x82C0C1A0 at 0x8289FDE8, from the join answer).
    listening: bool,
    /// +0x6C: the interesting players, command 3's list.
    interesting: Vec<u32>,
    /// 3.02's +0x10CC: the heat members' stream ids, command 3's list in a head-to-head session.
    pub heat: Vec<u32>,
    /// +0xD10: `{id, largest lag}` per accepted player (0x828A13C8, 0x8289F2D8), sorted by id.
    lags: Vec<(u32, i64)>,
    /// +0x1074: the UDP destination, one `SLIP` entry; every datagram the channel takes is from it.
    server: Option<SocketAddrV4>,
    downstream: Vec<SocketAddrV4>,
    pings: Vec<(Pending<Ping>, u32)>,
    /// Commands whose answers nothing reads, polled until they end.
    sent: Vec<RequestId>,
    note: Option<Subscription>,
    pub dropped: Dropped,
    pub notes: Vec<String>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("state", &self.state)
            .field("event", &self.event)
            .field("player", &self.player)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// The manager's constructor 0x8289F830 (from 0x824B57A0): state 0, the default periods, the enable byte 1, the
    /// handler of notification 0x65 installed (0x8289FA38).
    pub fn new(event: EventId, bigd: Bigd, head_to_head: bool, notifications: &Notifications) -> Self {
        Self {
            state: State::Join,
            event,
            bigd,
            head_to_head,
            join: None,
            retry_at: 0,
            player: 0,
            channel: None,
            sample_ms: 0,
            local_base: 0,
            stream_base: 0,
            join_base: 0,
            quantiser: Quantiser::default(),
            min_period: DEFAULT_MIN_PERIOD,
            max_period: DEFAULT_MAX_PERIOD,
            period: 0.0,
            keep: DEFAULT_KEEP,
            flags: 0,
            send_timer: 0.0,
            interest_timer: 0.0,
            ping_timer: 0.0,
            enabled: true,
            paused: false,
            friends: Vec::new(),
            listening: false,
            interesting: Vec::new(),
            heat: Vec::new(),
            lags: Vec::new(),
            server: None,
            downstream: Vec::new(),
            pings: Vec::new(),
            sent: Vec::new(),
            note: Some(notifications.subscribe(LANE)),
            dropped: Dropped::default(),
            notes: Vec::new(),
        }
    }

    /// Slot +0x1C (0x828A0BC0): the enable byte; turned on, the send timer restarts at 0.
    pub fn set_enabled(&mut self, enabled: bool) {
        let was = self.enabled;
        self.enabled = enabled;
        if !was {
            self.send_timer = 0.0;
        }
    }

    /// Slot +0x20 (0x828A0BE0, the live event's pause 0x82422640 through 0x824B53D8) and +0x24 (0x828A0BF0, its resume
    /// 0x824226D0 through 0x824B5400).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Slot +0x10 (0x8289ECB0, the live event's 0x824228F0 through 0x824B5428): state 3.
    pub fn leave(&mut self) {
        self.state = State::Leaving;
    }

    pub fn joined(&self) -> bool {
        self.player != 0 && self.channel.is_some()
    }

    /// Slot +0x14 (0x8289EC08): the session's clock in seconds, `(now − +0x1070) · 0.001` (0 while +0x1070 is 0), what
    /// `GhostManager_Update` hands the owner (0x824B61E8).
    pub fn clock(&self, now: u32) -> f32 {
        let elapsed = if self.local_base == 0 { 0 } else { now.wrapping_sub(self.local_base) as i32 };
        elapsed as f32 * 0.001
    }

    /// Slot +0x18 (0x8289EC68): the stream time, +0x1088 plus `now − +0x106C` (0 while +0x106C is 0).
    pub fn stream_time(&self, now: u32) -> u64 {
        let elapsed = if self.sample_ms == 0 { 0 } else { now.wrapping_sub(self.sample_ms) as i32 };
        self.stream_base.wrapping_add_signed(i64::from(elapsed))
    }

    /// 0x8289F700: a friend's `{user, stream id}` into +0x58 (a new user, or a changed id) and the id into +0x6C.
    pub fn add_friend(&mut self, user: u64, player: u32) {
        match self.friends.binary_search_by_key(&user, |&(u, _)| u) {
            Ok(i) if self.friends[i].1 == player => return,
            Ok(i) => self.friends[i].1 = player,
            Err(i) => self.friends.insert(i, (user, player)),
        }
        if let Err(i) = self.interesting.binary_search(&player) {
            self.interesting.insert(i, player);
        }
    }

    /// Whether `user` is among +0x58 (the predicate's lookup 0x824BA8F0).
    pub fn holds(&self, user: u64) -> bool {
        self.friends.binary_search_by_key(&user, |&(u, _)| u).is_ok()
    }

    /// 0x8289ED50: the stream id a user's attribute 0x801/1 names for this session's event: none without a user, for
    /// a user of status 1 (0x82C0B1E8 at 0x8289ED78), without the key (0x82C0B8B0) or with another event in its low
    /// word (against +0x104C, 0x8289EDA8-0x8289EDB4).
    fn attribute(&self, user: Option<(u8, ExtendedData)>) -> Option<u32> {
        let (status, data) = user?;
        let attribute = data.bigworld.filter(|_| status != 1)?;
        (attribute.event == self.event).then_some(attribute.player)
    }

    /// Slot +4 of the interface at +0x28 (0x8289FFE8), which the UserManager hands a user's key on a first `UserAdded`
    /// and on each extended-data update of a user it holds: the key's user put into +0x58 with the stream id its
    /// attribute names (0x8289F700 at 0x828A0054) unless that is the session's own (+0x1098, 0x828A0040-0x828A0048),
    /// or taken out of +0x58 when its attribute names none for this event (0x824BA0F0, 0x8289F7A8 at 0x828A0098).
    /// Nothing before the join answer put the interface among the listeners.
    pub fn told(&mut self, key: u64, directory: &dyn Directory) {
        if !self.listening {
            return;
        }
        match self.attribute(directory.user(key)) {
            Some(player) if player != self.player => self.add_friend(key, player),
            Some(_) => {}
            None => {
                if let Ok(i) = self.friends.binary_search_by_key(&key, |&(u, _)| u) {
                    self.friends.remove(i);
                }
            }
        }
    }
}

/// BlazeSDK's UserManager and the friend list as the session reads them (the game's [`Friends`]).
pub trait Directory {
    /// The friend list's members' keys in its order (0x82C061A0 of OnlineManager+0x5A0 with 1, at 0x8289FE50); none
    /// before the list came.
    fn friend_keys(&self) -> Vec<u64>;
    /// The user the manager holds for `key` (0x82C0B850 / 0x82C05C18): its status (0x82C0B1E8) and extended data.
    fn user(&self, key: u64) -> Option<(u8, ExtendedData)>;
}

impl Directory for Friends {
    fn friend_keys(&self) -> Vec<u64> {
        self.lists.friends.iter().flatten().map(|m| m.entity.get()).collect()
    }

    fn user(&self, key: u64) -> Option<(u8, ExtendedData)> {
        self.users.get(key).map(|user| (user.status(), user.data))
    }
}

/// No friend list and no users: a session that is told of nobody.
pub struct NoDirectory;

impl Directory for NoDirectory {
    fn friend_keys(&self) -> Vec<u64> {
        Vec::new()
    }

    fn user(&self, _: u64) -> Option<(u8, ExtendedData)> {
        None
    }
}

impl Session {
    /// One tick, as the online manager's update runs it: the state machine 0x828A0108 with the frame's seconds (the
    /// job list, 0x8289BF50), then what the hub's pump hands over (the answers: the join's 0x8289FAA0, the pings'
    /// 0x8289FF40; notification 0x65's handler 0x8289F5F8). The players it is told of go into `owner`, and its packets'
    /// records too. True when this tick ended the session (state 5).
    pub fn step(&mut self, s: &mut Step<'_>, owner: &mut records::Owner, taken: &mut Vec<records::Taken>) -> bool {
        match self.state {
            State::Join => self.send_join(s),
            State::Joining => {}
            State::Running => self.run(s, owner, taken),
            State::Leaving => self.send_leave(s),
            State::Retry => {
                // 0x828A0258…0x828A0274: the signed `now − deadline`
                if (s.now.wrapping_sub(self.retry_at) as i32) >= 0 {
                    self.retry_at = 0;
                    self.state = State::Join;
                }
            }
            // 0x828A0590: the completion 0x828A14D0 and the job's end. The completion takes the job off user 0's state
            // listeners (0x82BEF338 → the user state object's slot +0xC 0x82BF64C8 (vtable 0x821504B8): the list
            // removal 0x82C21DC8 at its +8, where the job base's constructor 0x828A15D8 put it through 0x82BEF308 /
            // slot +8 0x82BF6BA0; listed, a state change that carries an error (its listener 0x828A1778) ends the
            // job's requests in flight, 0x828A1678 → 0x82BF1260; the port's transport ends each request itself, one
            // whose account signed out or whose service cannot be reached with `OnlineError::Offline`), then calls
            // the delegate 0x824B56E0 (+4, vt+8) and sets +8 = 2
            State::Left => {
                self.poll_sent(s.online);
                return true;
            }
        }
        self.poll(s);
        self.take_notes(s, owner);
        self.poll_sent(s.online);
        false
    }

    /// 0x828A0148…0x828A0238: `BigWorldJoinRequest` with `EVID` and the `BIGD` block, its send time kept for the
    /// answer; state 1.
    fn send_join(&mut self, s: &mut Step<'_>) {
        let request = JoinRequest { event: self.event, data: self.bigd };
        match online::send::<Join>(s.online, &request) {
            Ok(pending) => {
                self.join = Some((pending, s.now));
                self.state = State::Joining;
            }
            Err(e) => {
                self.notes.push(format!("bigworld: join not sent: {e}"));
                self.refused(s.now);
            }
        }
    }

    /// 0x8289FF1C: a refused or failed join: state 4, the next try at `now + 5000`.
    fn refused(&mut self, now: u32) {
        self.state = State::Retry;
        self.retry_at = now.wrapping_add(RETRY_MS);
    }

    fn poll(&mut self, s: &mut Step<'_>) {
        if let Some((pending, sent)) = self.join {
            match pending.poll(s.online) {
                Status::Pending => {}
                Status::Ready(answer) => {
                    self.join = None;
                    self.join_answer(s, answer, sent);
                }
            }
        }
        let mut answers = Vec::new();
        self.pings.retain(|(pending, sent)| match pending.poll(s.online) {
            Status::Pending => true,
            Status::Ready(answer) => {
                answers.push((answer, *sent));
                false
            }
        });
        for (answer, sent) in answers {
            match answer {
                Ok(PingResponse { time }) => self.ping_answer(time, sent, s.now),
                Err(e) => self.notes.push(format!("bigworld: ping failed: {e}")),
            }
        }
    }

    fn poll_sent(&mut self, online: &mut dyn Online) {
        self.sent.retain(|id| matches!(online.poll(*id), Status::Pending));
    }

    /// Sends `request` of `E`, whose answer nothing reads (commands 2 to 5 have no completion that reads it).
    fn fire<E: ssx_ridernet_proto::Endpoint>(&mut self, online: &mut dyn Online, request: &E::Request) {
        match online::send::<E>(online, request) {
            Ok(pending) => self.sent.push(pending.id()),
            Err(e) => self.notes.push(format!("bigworld: {} not sent: {e}", E::PATH)),
        }
    }
}

impl Session {
    /// The join's answer 0x8289FAA0 (`sent` the tick the request went at, the stub's r7): an error goes to the retry
    /// (0x8289FAD4 → 0x8289FF1C). Else the quantiser from `HASH` (0x8289E8C0); the clocks `TIME` + half the round trip
    /// (`srawi` of `now − sent`, 0x8289FAF8…0x8289FB38) with +0x106C and +0x1070 the tick; state 2; the send and
    /// interest timers 0; the flags from `JSET`; the socket opened toward one `SLIP` entry picked at random
    /// (0x8289FB80, 0x8289FC78 `GlobalRandom_Below`; a failure goes to the retry, 0x8289FB8C); `PLID`; the periods from
    /// `SEND` — 3.02's head-to-head session takes `EXSN` (TU2 0x8286F82C) —; the `DNST` list; the ping timer 0
    /// (0x8289FDD8); +0x58 and +0x6C emptied (0x8289FDF8…0x8289FE40).
    fn join_answer(&mut self, s: &mut Step<'_>, answer: Result<JoinResponse, OnlineError>, sent: u32) {
        let r = match answer {
            Ok(r) => r,
            Err(e) => {
                self.notes.push(format!("bigworld: join refused: {e}"));
                self.refused(s.now);
                return;
            }
        };
        let now = s.now;
        self.quantiser = Quantiser { base: r.hashing.min, bits: r.hashing.bits, shift: r.hashing.shift() };
        let half = (now.wrapping_sub(sent) as i32) >> 1;
        let base = r.time.wrapping_add_signed(i64::from(half));
        self.sample_ms = now;
        self.local_base = now;
        self.state = State::Running;
        self.interest_timer = 0.0;
        self.send_timer = 0.0;
        self.join_base = base;
        self.stream_base = base;
        let send = match (self.head_to_head, r.head_to_head_send) {
            (true, Some(exsn)) => exsn,
            _ => r.send,
        };
        self.flags = send.flags;
        let server = r.servers[ssx_assets::career::random::below(r.servers.len() as u32) as usize].get();
        if let Err(e) = s.datagrams.open(server) {
            self.notes.push(format!("bigworld: no UDP channel: {e}"));
            self.refused(now);
            return;
        }
        self.server = Some(server);
        self.player = r.player;
        self.channel = Some(ClientChannel::new(&r.stream_key, r.player));
        self.min_period = send.min_period;
        self.max_period = send.max_period;
        // `fmadds f6,f7,f10,f11`: CURS · (1/255) · (MAXR − MINR) + MINR, one rounding
        let curs = f32::from(send.current) * f32::from_bits(0x3B80_8081);
        self.period = curs.mul_add(send.max_period - send.min_period, send.min_period);
        self.keep = f32::from(send.keep_alive);
        self.downstream = r.downstream.iter().map(|a| a.get()).collect();
        self.ping_timer = 0.0;
        self.friends.clear();
        self.interesting.clear();
        // 0x8289FDE8: the interface among the UserManager's listeners; then the friend list's walk 0x8289FE80-0x8289FF0C:
        // each friend with a user whose attribute names this event, its stream id into +0x58 (0x8289FF00)
        self.listening = true;
        for key in s.directory.friend_keys() {
            if let Some(player) = self.attribute(s.directory.user(key)) {
                self.add_friend(key, player);
            }
        }
        self.notes.push(format!("bigworld: joined as stream {} toward {server}", r.player));
    }

    /// The ping's answer 0x8289FF40 (an error changes nothing, 0x8289FF74): half the round trip; +0x1070 moved by the
    /// clock's drift (the stream time it predicted less `TIME` + half, in 32 bits); +0x106C the tick; +0x1088 `TIME`
    /// + half.
    fn ping_answer(&mut self, time: u64, sent: u32, now: u32) {
        let half = i64::from((now.wrapping_sub(sent) as i32) >> 1);
        let elapsed = if self.sample_ms == 0 { 0 } else { now.wrapping_sub(self.sample_ms) as i32 };
        let predicted = self.stream_base.wrapping_add_signed(i64::from(elapsed)) as u32;
        self.sample_ms = now;
        self.stream_base = time.wrapping_add_signed(half);
        let drift = predicted.wrapping_sub(time as u32).wrapping_sub(half as u32);
        self.local_base = drift.wrapping_add(self.local_base);
    }

    /// State 3 (0x828A0518…0x828A0580): the requests in flight cancelled (0x8289F130), the socket closed, the handler
    /// removed (0x82AF7BB0), command 2 sent; state 5.
    fn send_leave(&mut self, s: &mut Step<'_>) {
        if let Some((pending, _)) = self.join.take() {
            pending.cancel(s.online);
        }
        for (pending, _) in self.pings.drain(..) {
            pending.cancel(s.online);
        }
        s.datagrams.close();
        self.channel = None;
        self.note = None;
        // PORT(choice): the port's commands after the join name their session ([`SessionRequest`]); a session the
        // service never answered has none to name, so its leave is not sent (the service ends that session on its
        // timeout or at the account's next join). The console sent command 2 in every case.
        if self.player != 0 {
            self.fire::<Leave>(s.online, &SessionRequest { session: self.player });
        }
        self.state = State::Left;
    }
}

impl Session {
    /// The handler 0x8289F5F8 for each notification 0x65 that came for this session: each record handed to the
    /// validator ([`records::Owner::add`]); an accepted id gets its `{id, 0}` lag entry (0x828A13C8) and joins +0x6C
    /// (0x8241A170), a refused one goes to command 5 and leaves +0xD10 (0x8289F6A4…0x8289F6AC → 0x8289F558).
    fn take_notes(&mut self, s: &mut Step<'_>, owner: &mut records::Owner) {
        let Some(note) = self.note.as_mut() else { return };
        let mut notes = Vec::new();
        while let Some(n) = note.take() {
            notes.push(n);
        }
        for n in notes {
            let Notification::InterestingPlayers(list) = n else { continue };
            // the port's notification names its session (`InterestingPlayers::to`): another session's is not this one's
            if self.player == 0 || list.to != self.player {
                self.notes.push(format!("bigworld: a notification 0x65 for session {} is not ours", list.to));
                continue;
            }
            for p in &list.players {
                // PORT(choice): +0x6C takes at most `MAX_OFFERED` ids in a session, the bound the service keeps; an id
                // beyond it from a hostile service is refused as the validator refuses one. The console's set grew
                // without a bound.
                let room = self.interesting.len() < ssx_ridernet_proto::bigworld::MAX_OFFERED;
                if room && owner.add(p.player, &p.data, s.now) {
                    if let Err(i) = self.lags.binary_search_by_key(&p.player, |&(id, _)| id) {
                        self.lags.insert(i, (p.player, 0));
                    }
                    if let Err(i) = self.interesting.binary_search(&p.player) {
                        self.interesting.insert(i, p.player);
                    }
                } else {
                    self.reject(s.online, p.player);
                }
            }
        }
    }

    /// The reject sender 0x8289F558: command 5 for `player` (0x8289F5C8 → 0x828A0848), its lag entry erased
    /// (0x8289F5D0 → 0x828A1448).
    pub fn reject(&mut self, online: &mut dyn Online, player: u32) {
        if self.player != 0 {
            self.fire::<RejectInterestingPlayer>(online, &RejectRequest { session: self.player, player });
        }
        if let Ok(i) = self.lags.binary_search_by_key(&player, |&(id, _)| id) {
            self.lags.remove(i);
        }
    }

    /// The command 4 sender 0x82504B98 for the pairs `pairs` (none for an empty range, 0x82504BF4…0x82504BF8).
    pub fn update_streams(&mut self, online: &mut dyn Online, pairs: &[records::StreamPair]) {
        if pairs.is_empty() || self.player == 0 {
            return;
        }
        let streams = pairs.iter().map(|p| StreamMask { player: p.player, mask: p.mask }).collect();
        self.fire::<UpdatePlayerStreams>(online, &PlayerStreamsRequest { session: self.player, streams });
    }

    /// State 2 (0x828A0284…0x828A0514): the datagrams drained (at most [`DRAIN`]), the position packet when the send
    /// timer runs out (reset to the period), command 3 when the interest timer does (reset to 3.0), the heartbeat and
    /// command 6 when the ping timer does (reset to `KEEP`). A timer runs out at 0 or below (`fcmpu` with 0, `bgt`
    /// skips).
    fn run(&mut self, s: &mut Step<'_>, owner: &mut records::Owner, taken: &mut Vec<records::Taken>) {
        self.drain(s, owner, taken);
        self.send_timer -= s.dt;
        if ran_out(self.send_timer) {
            self.send_position(s);
            self.send_timer = self.period;
        }
        self.interest_timer -= s.dt;
        if ran_out(self.interest_timer) {
            self.send_interest(s);
            self.interest_timer = INTEREST_PERIOD_S;
        }
        self.ping_timer -= s.dt;
        if ran_out(self.ping_timer) {
            self.send_heartbeat(s);
            self.send_ping(s);
            self.ping_timer = self.keep;
        }
    }
}

/// A timer ran out: not above 0 (`fcmpu` with 0.0 and `bgt` over the action, so an unordered compare acts too).
fn ran_out(t: f32) -> bool {
    t.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
}

impl Session {
    /// 0x828A0284…0x828A02FC: the waiting datagrams taken through the channel (the relay's challenge answered), each
    /// game packet checked by the validator 0x828A08F8 ([`packet::accepts`]) and only a type 1 applied (0x828A02E4).
    fn drain(&mut self, s: &mut Step<'_>, owner: &mut records::Owner, taken: &mut Vec<records::Taken>) {
        let Some(server) = self.server.filter(|_| self.channel.is_some() && s.datagrams.is_open()) else { return };
        let mut buffer = [0u8; ssx_ridernet_proto::bigworld::envelope::MAX_DATAGRAM_BYTES];
        for _ in 0..DRAIN {
            let Some(n) = s.datagrams.receive(&mut buffer) else { break };
            let Some(channel) = self.channel.as_mut() else { return };
            match channel.receive(&buffer[..n]) {
                Ok(Received::Answer(answer)) => s.datagrams.send(&answer),
                Ok(Received::Packet(body)) => match packet::accepts(body) {
                    Some(Kind::Stream) => {
                        let body = body.to_vec();
                        self.apply(&body, server, s.now, owner, taken);
                    }
                    Some(Kind::Heartbeat) | None => self.dropped.packets += 1,
                },
                Err(_) => self.dropped.datagrams += 1,
            }
        }
    }
}

impl Session {
    /// The type-1 apply 0x8289F3D8 for a packet from `source`: the stream time now; the lag `max(0, now − the packet's
    /// time)` and the largest one held for its sender (0x8289F2D8: kept and returned for a sender in +0xD10, the lag
    /// itself for another); the sample time `(time + period_ms(scale) − +0x1090 + lag)` read as an unsigned integer
    /// (0x828843D0), rounded to a float and · 0.001 (0x8289F4D0…0x8289F4F0); then each record to the owner
    /// (0x8289F4F8…0x8289F548).
    fn apply(
        &mut self,
        body: &[u8],
        source: SocketAddrV4,
        now: u32,
        owner: &mut records::Owner,
        taken: &mut Vec<records::Taken>,
    ) {
        let Some(stream) = packet::Stream::new(body) else { return };
        let time = stream.time();
        let lag = (self.stream_time(now) as i64).wrapping_sub(time as i64).max(0);
        let sender = stream.sender();
        let lag = match self.lags.binary_search_by_key(&sender, |&(id, _)| id) {
            Ok(i) => {
                let held = &mut self.lags[i].1;
                if lag > *held {
                    *held = lag;
                }
                *held
            }
            Err(_) => lag,
        };
        let period = packet::period_ms(stream.scale(), self.min_period, self.max_period);
        let sum = period.wrapping_sub(self.join_base as i64).wrapping_add(lag).wrapping_add(time as i64);
        let seconds = ((sum as u64) as f64) as f32 * f32::from_bits(0x3A83_126F);
        for record in stream.records() {
            if let Some(t) = owner.receive(sender, record.index, record.payload, seconds, source, now) {
                taken.push(t);
            }
        }
    }

    /// The position packet 0x8289EE80 (only with the enable byte, `JSET` bit 0 and no pause, 0x8289EE90…0x8289EEB8):
    /// the local position packed by the quantiser, the scale from the period (0x8289EF44…0x8289EF98), the stream
    /// time, the `PLID`, the two records into the 500-byte buffer (0x828AAF70, 0x828AAEF8), sent to the destination.
    fn send_position(&mut self, s: &mut Step<'_>) {
        if !self.enabled || self.flags & SEND_STREAMS == 0 || self.paused {
            return;
        }
        let Some(local) = s.local else { return };
        let packed = self.quantiser.pack(local.position);
        let scale = packet::send_scale(self.period, self.min_period, self.max_period);
        let time = self.stream_time(s.now);
        let records: [&[u8]; 2] = [&local.posi, &local.gmpy];
        let body = packet::pack(Kind::Stream, time, self.player, packed, scale, &records, packet::SEND_BUFFER_BYTES);
        if body.is_empty() {
            return;
        }
        if let Some(datagram) = self.channel.as_mut().and_then(|c| c.stream(&body)) {
            s.datagrams.send(&datagram);
        }
    }

    /// Command 3 (0x828A0338…0x828A0444): the local position packed as the packet's is, and +0x6C — 3.02's
    /// head-to-head session names its heat's stream ids (+0x10CC) with `FLAG` bit 0x4 instead (TU2 0x8286FF48…
    /// 0x8286FFD4, X35 §2.3).
    fn send_interest(&mut self, s: &mut Step<'_>) {
        let hash = s.local.map(|l| self.quantiser.pack(l.position)).unwrap_or(0);
        let (flags, players) =
            if self.head_to_head { (FLAG_HEAD_TO_HEAD, self.heat.clone()) } else { (0, self.interesting.clone()) };
        let request = InterestingPlayersRequest { session: self.player, hash, flags, players };
        self.fire::<RequestInterestingPlayers>(s.online, &request);
    }

    /// The heartbeat 0x8289F068: the 8-byte type-0 packet to every `DNST` address, through the channel.
    fn send_heartbeat(&mut self, s: &mut Step<'_>) {
        let beat = packet::heartbeat(self.player);
        // PORT(choice): the channel speaks to the one `SLIP` address it opened (`Datagrams::open`), so a `DNST` entry
        // gets its heartbeat only when it is that address (every `DNST` entry is a `SLIP` one, `JoinResponse`'s check;
        // the port's service names one of each). The console's socket sent to each `DNST` address.
        let server = self.server;
        for _ in self.downstream.iter().filter(|d| Some(**d) == server) {
            if let Some(datagram) = self.channel.as_mut().and_then(|c| c.stream(&beat)) {
                s.datagrams.send(&datagram);
            }
        }
    }

    /// Command 6 (0x828A04EC) with its send tick for the answer 0x8289FF40.
    fn send_ping(&mut self, s: &mut Step<'_>) {
        match online::send::<Ping>(s.online, &SessionRequest { session: self.player }) {
            Ok(pending) => self.pings.push((pending, s.now)),
            Err(e) => self.notes.push(format!("bigworld: ping not sent: {e}")),
        }
    }
}

/// A session in the online manager's job list (+0x678, appended by 0x8289D258 at its tail): its UDP channel, opened
/// through the game's RiderNet at its first tick (the socket the join's answer opens, 0x8289FB84, and state 3
/// destroys, 0x828A052C), and the ghost controller it was made for.
struct Job {
    session: Session,
    channel: Option<Box<dyn Datagrams>>,
    /// The controller generation ([`BigWorld::reset`] starts the next) whose +4 is the session's provider (+0x1048)
    /// and whose +0x1F0 its completion delegate clears.
    controller: u64,
    id: u64,
}

/// BigWorld's sessions and the ghost controller's side of them (`GhostController`): the online manager's jobs, the
/// controller's link to the one it made last (+0x1F0: written by 0x824B57A0, cleared by the session's completion
/// delegate 0x824B56E0), the replication owner (+0x1C0), 3.02's heat member sets (+0x1F4 this round's, +0x208 the last
/// round's) and what the level hands each frame.
#[derive(Default)]
pub struct BigWorld {
    pub owner: records::Owner,
    jobs: Vec<Job>,
    /// +0x1F0: the job the controller reaches (its hooks, the ghost manager's update).
    link: Option<u64>,
    next_id: u64,
    controller: u64,
    /// Requests of ended jobs whose answers nothing reads, polled until they end.
    sent: Vec<RequestId>,
    /// 3.02's +0x1F4 / +0x208: `{BLID, UID}` keys (X35 §2.2).
    round: Vec<(ssx_ridernet_proto::EntityId, u32)>,
    last_round: Vec<(ssx_ridernet_proto::EntityId, u32)>,
    /// The local rider the level handed for this frame (the provider's slots +0x08 / +0x0C).
    pub local: Option<Local>,
    /// The `BIGD` block's two gear bits as the game setup holds them each frame (bit 0: `GAMESETUPDATA_HeadLamp`'s
    /// slot +0x30 not −1, UI 0x239; bit 1: `GAMESETUPDATA_IceAxe`'s, UI 0x235; 0x824227F0…0x82422888).
    pub gear: u8,
    /// The own rider's level, from 1 (0: not known).
    pub level: u8,
    /// The ghost manager's last write of the linked session's enable byte (slot +0x1C) in this frame's executions:
    /// `GhostManager_OnRaceStart` 1 (0x824B62EC), the update's ready-loop latch while the race's ghost list is off
    /// (0x824B6274…0x824B6294), `GhostManager_StopRecording` 0 (0x824B5338) and `GhostManager_OnRestart` 0
    /// (0x824B5BCC); none without a level.
    pub enable: Option<bool>,
    /// What the stores took this frame, for the spawner's entries, and the records the owner removed.
    pub taken: Vec<records::Taken>,
    pub removed: Vec<u32>,
    /// The `GMPY` samples taken since the level's spawner last took them ([`Self::spawner_sync`]); dropped by a frame
    /// that follows one without a spawner (the `GMPY` handler 0x824BE230 pushes into the entry a record holds, and none
    /// is held without a level).
    poses: Vec<records::Taken>,
    /// A spawner took the samples since the last frame.
    synced: bool,
    /// The controller the spawner last took the records of: a new one (the level's end, [`Self::reset`]) is the
    /// module's teardown, which releases every entry (0x825029E8 → 0x82502878).
    spawner_controller: Option<u64>,
    pub notes: Vec<String>,
    /// The origin of the millisecond clock ([`Self::tick`]).
    origin: Option<std::time::Instant>,
}

impl std::fmt::Debug for BigWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BigWorld")
            .field("session", &self.session())
            .field("jobs", &self.jobs.len())
            .field("records", &self.owner.records().len())
            .finish_non_exhaustive()
    }
}

impl BigWorld {
    /// The session the controller reaches (+0x1F0).
    pub fn session(&self) -> Option<&Session> {
        let id = self.link?;
        self.jobs.iter().find(|j| j.id == id).map(|j| &j.session)
    }

    fn session_mut(&mut self) -> Option<&mut Session> {
        let id = self.link?;
        self.jobs.iter_mut().find(|j| j.id == id).map(|j| &mut j.session)
    }

    /// The sessions in the online manager's list, the linked one among them.
    pub fn jobs(&self) -> usize {
        self.jobs.len()
    }

    /// 0x824B57A0 (from the live event's 0x82422760): a new session for `event` with the block `bigd`, appended to the
    /// online manager's jobs (0x8289D258) and linked (+0x1F0, 0x824B58F4) in place of the last — which, while it runs,
    /// stays in the list; paused when the live event is (0x824228CC…0x824228DC). 3.02's builder TU2 0x823F8F40 adds
    /// the head-to-head byte.
    pub fn create(
        &mut self,
        event: EventId,
        bigd: Bigd,
        head_to_head: bool,
        paused: bool,
        notifications: &Notifications,
    ) {
        let mut session = Session::new(event, bigd, head_to_head, notifications);
        session.set_paused(paused);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.jobs.push(Job { session, channel: None, controller: self.controller, id });
        self.link = Some(id);
    }

    /// The live event's 0x824228F0 → 0x824B5428: the linked session's leave (slot +0x10), when there is one.
    pub fn leave(&mut self) {
        if let Some(s) = self.session_mut() {
            s.leave();
        }
    }

    /// 0x82422640 / 0x824226D0 through 0x824B53D8 / 0x824B5400.
    pub fn set_paused(&mut self, paused: bool) {
        if let Some(s) = self.session_mut() {
            s.set_paused(paused);
        }
    }

    /// The controller's end with its level: the owner, the link and the heat sets gone; the next controller starts
    /// with none (its constructor's +0x1F0 = 0). The sessions stay in the online manager's list until they end.
    pub fn reset(&mut self) {
        for job in &mut self.jobs {
            if job.controller == self.controller && !matches!(job.session.state, State::Leaving | State::Left) {
                // PORT(choice): a session still running when its controller goes is made to leave. Its provider is
                // the controller's +4 (manager+0x1048, read by every position packet and every received record) and
                // its completion delegate writes the controller's +0x1F0 (0x824B56E0); the console's controller
                // destructor did not stop it, so its next tick read the freed controller.
                job.session.leave();
            }
            if job.controller == self.controller {
                // the session's handler of notification 0x65 fed the freed controller (0x8289F5F8 → manager+0x1048)
                job.session.note = None;
            }
        }
        self.owner = records::Owner::default();
        self.link = None;
        self.controller = self.controller.wrapping_add(1);
        self.round.clear();
        self.last_round.clear();
        self.local = None;
        self.enable = None;
        self.taken.clear();
        self.removed.clear();
    }

    /// The ghost controller's shutdown at a restart (FMGhost's 0x824BBA68 → 0x824B6CD8, whose 0x824B6BB0 runs first):
    /// every record of the owner and its `SNDR` map emptied (0x82539A58 at 0x824B6BD8, again 0x82539B88 at
    /// 0x824B6D0C: both vectors' ends set to their beginnings), the controller's counter +0x1E4 kept, so the next
    /// records' keys go on from it. The `GMPY` samples not yet in an entry's ring went into rings that the spawner's
    /// teardown destroys with the entities (0x825029E8 at 0x824B6D04). The session (+0x1F0) is not touched: its packets'
    /// records find no key now and are dropped (0x824B548C), and the owner pass has nothing to ask. The restart's level
    /// message makes it leave (0x824285C0 state 2 → 0x824259D0 → 0x824228F0) and the restarted ride's start answer makes
    /// the next (0x8242DC84 → 0x82422760), whose notifications 0x65 make the streamed players' records again.
    pub fn restart(&mut self) {
        self.owner.clear();
        self.poses.clear();
    }

    /// One frame, at the millisecond clock ([`Self::tick`]).
    pub fn frame(
        &mut self,
        ridernet: &mut dyn crate::game::ridernet::RiderNet,
        directory: &dyn Directory,
        told: &[u64],
        dt: f32,
    ) {
        let now = self.tick();
        self.frame_at(ridernet, directory, told, now, dt);
    }

    /// The millisecond clock 0x830475B0 (0x83047558 through `[0x839119A4]`: the time base over the performance
    /// frequency / 1000), wrapping in 32 bits as its word does: the milliseconds since the holder's first frame, on
    /// the system's monotonic clock.
    fn tick(&mut self) -> u32 {
        let origin = *self.origin.get_or_insert_with(std::time::Instant::now);
        // the low 32 bits of the count, the console's wrapping word
        (origin.elapsed().as_millis() & u128::from(u32::MAX)) as u32
    }
}

impl BigWorld {
    /// [`Self::frame`] at the tick `now`: the ghost manager's enable write to the linked session ([`Self::enable`]);
    /// the online manager's update (0x8289C178): each job's tick in the list's order (0x8289BF50), a job whose tick
    /// ended it destroyed and unlinked, then the hub's pump with the answers and notifications that came; then
    /// `GhostManager_Update`'s owner pass (0x824B6214) at the linked session's clock (slot +0x14; 0 without one,
    /// 0x824B61CC), its asks sent through the linked session (command 4 0x82539A44, command 5 0x824B5678; neither
    /// without one). `told` are the users the UserManager handed its listeners since the last frame
    /// ([`Friends::told`]), each to every session's slot +4 ([`Session::told`]) after the ticks.
    pub fn frame_at(
        &mut self,
        ridernet: &mut dyn crate::game::ridernet::RiderNet,
        directory: &dyn Directory,
        told: &[u64],
        now: u32,
        dt: f32,
    ) {
        self.taken.clear();
        if let Some(enable) = self.enable.take()
            && let Some(s) = self.session_mut()
        {
            s.set_enabled(enable);
        }
        for job in &mut self.jobs {
            if job.channel.is_none() {
                job.channel = Some(ridernet.datagrams());
            }
        }
        let online = ridernet.online();
        let mut scratch = records::Owner::default();
        let mut ended = Vec::new();
        for job in &mut self.jobs {
            let Some(channel) = job.channel.as_mut() else { continue };
            // a session of a controller that went has no owner to feed (its notifications were dropped at the reset)
            let owner = if job.controller == self.controller { &mut self.owner } else { &mut scratch };
            let mut step = Step { online: &mut *online, datagrams: channel.as_mut(), now, dt, local: None, directory };
            if job.controller == self.controller && self.link == Some(job.id) {
                step.local = self.local.as_ref();
            }
            if job.session.step(&mut step, owner, &mut self.taken) {
                ended.push((job.id, job.controller));
                // the leave's request outlives its job, read to its end
                self.sent.append(&mut job.session.sent);
            }
            self.notes.append(&mut job.session.notes);
        }
        for (id, controller) in ended {
            // state 5 (0x828A0590 → 0x828A14D0): the completion delegate 0x824B56E0 clears its controller's +0x1F0,
            // whichever session it links; the job returns 2 and the online manager destroys it (0x8289BF90)
            if controller == self.controller {
                self.link = None;
            }
            self.jobs.retain(|j| j.id != id);
        }
        // the UserManager's walker 0x82C0FCD0 over its listeners, each session's interface at +0x28 among them
        for &key in told {
            for job in &mut self.jobs {
                job.session.told(key, directory);
            }
        }
        if !std::mem::take(&mut self.synced) {
            self.poses.clear();
        }
        self.poses.extend(self.taken.iter().filter(|t| t.tag == records::Tag::Gmpy).cloned());
        let online = ridernet.online();
        self.sent.retain(|id| matches!(online.poll(*id), Status::Pending));
        let clock = self.session().map_or(0.0, |s| s.clock(now));
        let refuse = self.session().is_some_and(|s| s.head_to_head);
        let friends = self.session().map(|s| s.friends.clone()).unwrap_or_default();
        // the predicate 0x824B65C8: no session gives 0 (0x824B65E8); else the record's +0x1868 among +0x58 (0x824BA8F0)
        let wanted = |user: u64| friends.binary_search_by_key(&user, |&(u, _)| u).is_ok();
        let mut asks = Vec::new();
        self.removed = self.owner.update(clock, now, refuse, &wanted, &mut asks);
        let Some(session) = self.session_mut() else { return };
        for ask in asks {
            match ask {
                records::Ask::Stream(player) => {
                    session.update_streams(online, &[records::StreamPair { player, mask: 1 }]);
                }
                records::Ask::Refuse(player) => session.reject(online, player),
            }
        }
    }
}

impl BigWorld {
    /// 3.02's TU2 0x823F95C8 for a heat update in states 0 and 1 with its ready members other than the player
    /// (`members`: `{BLID, UID}`, [`super::Message::HeatGhosts`]), all three steps doing nothing without a session:
    /// TU2 0x8247FBE0 (this round's set becomes the last round's, TU2 0x82483948, and is emptied); each member into
    /// this round's set (TU2 0x82480220: a duplicate refused, TU2 0x82484960) and out of the last round's; then
    /// TU2 0x8247EF48: the session's uid set made of this round's UIDs (TU2 0x8286F6B0 drops the BLID), each last-round
    /// member who is no longer one refused through the owner when it maps to a record (TU2 0x82504090, then
    /// TU2 0x82504440 with the flag 1), and the last round's set emptied (X35 §1–§2).
    pub fn heat_round(&mut self, online: &mut dyn Online, members: &[(ssx_ridernet_proto::EntityId, u32)]) {
        if self.session().is_none() {
            return;
        }
        self.last_round = std::mem::take(&mut self.round);
        for &key in members {
            if !self.round.contains(&key) {
                self.round.push(key);
            }
            self.last_round.retain(|k| *k != key);
        }
        let mut heat: Vec<u32> = self.round.iter().map(|&(_, uid)| uid).collect();
        heat.sort_unstable();
        heat.dedup();
        let mut asks = Vec::new();
        for &(_, uid) in &self.last_round {
            if let Some(key) = self.owner.key_of(uid) {
                self.owner.refuse(key, &mut asks);
            }
        }
        self.last_round.clear();
        let Some(session) = self.session_mut() else { return };
        session.heat = heat;
        for ask in asks {
            if let records::Ask::Refuse(player) = ask {
                session.reject(online, player);
            }
        }
    }
}

impl super::LiveEvents {
    /// 0x82422760 (from the start's answer at 0x8242DC84; 3.02's TU2 0x823F8F40 from TU2 0x824008B0): while the client
    /// configuration's `bigworld_enabled` is set (OnlineManager+0x66A, 0x824227B0), a session for the record's event
    /// with the `BIGD` block of UI 0xA7 (0x823A0128 at 0x824227E4), the signed-in account's id and name
    /// (0x825050B0, 0x824348B0) and the two gear bits (the head lamp's and the ice axe's slot not −1,
    /// 0x824227F0…0x82422888); paused when the manager is (0x824228CC…0x824228DC).
    pub(super) fn bigworld_start(&mut self, p: &super::Parts<'_>, r: &super::cache::Entry) {
        if !self.bigworld_enabled {
            return;
        }
        let Some(me) = p.me else {
            self.notes.push("bigworld: no account to join with".into());
            return;
        };
        let word = p.values.int(crate::game::fe::setup::CHARACTER_KEY).cast_unsigned();
        let bigd = Bigd::new(word, me.id.get(), me.name.as_str().as_bytes(), self.bigworld.gear)
            .with_level(self.bigworld.level);
        let head_to_head = !self.watch.on && self.h2h_record(r);
        self.bigworld.create(r.event, bigd, head_to_head, self.paused, p.notifications);
    }
}

impl super::LiveEvents {
    /// 0x824228F0 (from the ride's ends 0x8242EB80 / 0x8242EE98, the cleanup 0x824259D0 and a state change 0x82423480):
    /// while `bigworld_enabled` is set (0x82422910), the session's leave (0x824B5428).
    pub(super) fn bigworld_leave(&mut self) {
        if self.bigworld_enabled {
            self.bigworld.leave();
        }
    }

    /// 0x82422640 / 0x824226D0: while `bigworld_enabled` is set (0x824226A0 / 0x82422730), the session paused or
    /// resumed (0x824B53D8 / 0x824B5400).
    pub(super) fn bigworld_pause(&mut self, paused: bool) {
        if self.bigworld_enabled {
            self.bigworld.set_paused(paused);
        }
    }
}

/// The `BIGD` block's flags from the game setup (0x824227F0…0x82422888): bit 0 when `GAMESETUPDATA_HeadLamp` (UI
/// 0x239) has a slot (+0x30 not −1), bit 1 when `GAMESETUPDATA_IceAxe` (UI 0x235) has.
pub fn gear_bits(setup: &crate::game::fe::setup::GameSetup) -> u8 {
    let has = |name: &str| {
        crate::game::fe::setup::GEAR_NAMES
            .iter()
            .position(|n| *n == name)
            .and_then(|i| setup.gear.get(i))
            .is_some_and(|g| !g.is_cleared())
    };
    u8::from(has("HeadLamp")) | (u8::from(has("IceAxe")) << 1)
}

/// The ride's side of BigWorld: the level hands the local rider and the ghost manager's enable write each frame, the
/// heat's ready members (3.02), and the ghost controller's end.
impl crate::game::GameUi {
    /// 3.02's TU2 0x823F95C8 for [`super::Message::HeatGhosts`] ([`BigWorld::heat_round`]).
    pub fn bigworld_heat_round(&mut self, members: &[(ssx_ridernet_proto::EntityId, u32)]) {
        let online = self.ridernet.get().online();
        self.live_events.bigworld.heat_round(online, members);
    }

    /// The local rider for the session's next packet (the provider 0x824B5450's slots, [`Local`]) and the ghost
    /// manager's enable write ([`BigWorld::enable`]), each frame of a level.
    pub fn bigworld_rider(&mut self, local: Option<Local>, enable: Option<bool>) {
        self.live_events.bigworld.local = local;
        self.live_events.bigworld.enable = enable;
    }

    /// The ghost controller's end with its level ([`BigWorld::reset`]).
    pub fn bigworld_reset(&mut self) {
        self.live_events.bigworld.reset();
    }

    /// The ghost controller's shutdown at a restart ([`BigWorld::restart`]).
    pub fn bigworld_restart(&mut self) {
        self.live_events.bigworld.restart();
    }
}
