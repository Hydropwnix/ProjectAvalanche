//! The manager's ride: the record the screens hand it, joining (0x8242B580 / 0x82429FC8), the race start's latch
//! (0x8241D4B0), the gameplay states (0x824285C0), the ride's start with its fee (0x8242F050 / 0x8242D6D0) and its
//! notice to the friends (0x824533A8), the timing ping (0x8241C6E0 / 0x8241C4E0), the ride's end and its result
//! (0x8242EB80, 0x8242EE98, 0x82436218, 0x8242AFB0), the post (0x82426AC0 / 0x82425C68), the cleanup (0x824259D0), the
//! last call (0x82423550), the end (0x8241E188), the pause (0x82422640 / 0x824226D0) and the per-frame clock
//! (0x8242C148).
// Docs/architecture/ridernet-gameevents.md §5

use ssx_physics::event::EventResult;
use ssx_ridernet_proto::Empty;
use ssx_ridernet_proto::activityfeed::{NoticeRequest, OutgoingPost, PostAnswer, PostId, PostNotification, PostToWall};
use ssx_ridernet_proto::liveevents::{
    BracketInfo, CompetingState, EndCompeting, EventId, EventRequest, EventSetting, JoinEvent, PostResult,
    PostResultRequest, ScoreId, StartCompeting, StartCompetingRequest, SubscribeBrackets, TimingPing,
    TimingPingResponse, UnsubscribeBrackets,
};
use ssx_ridernet_proto::online::{self, Online, OnlineError, Pending, Status};
use ssx_ridernet_proto::wall::{LiveEventJoined, LiveEventStartedCompeting};

use super::brackets::{self, NONE, beats};
use super::cache::Entry;
use super::clock::{self, Style};
use super::ride_end::{RideEnd, XpBounds};
pub use super::ride_end::{RideResult, ride_result};
use super::{Leader, LiveEvents, Message, Parts, lane, ui};
use crate::game::activity::wall::{Wall, post_request};
use crate::game::fe::setup::CHARACTER_KEY;
use ssx_assets::career::profile::{ATTRIB_CREDITS, ATTRIB_EARNED, ATTRIB_MPUR};
use ssx_ridernet_proto::heat::PlayerState;

/// The persistent stats the manager adds to (the stats service's indices 0x21 … 0x24 and 0x27; registration 0x82588318).
pub mod stat {
    pub const COMPETED_RACE: &str = "NumTimesCompetedRaceLiveEvent";
    pub const COMPETED_TRICK: &str = "NumTimesCompetedTrickLiveEvent";
    pub const COMPETED_SURVIVE: &str = "NumTimesCompetedSurviveLiveEvent";
    pub const COMPETED_CUSTOM: &str = "NumTimesCompetedCustomLiveEvent";
    /// Index 0x27, scope 2 despite its name: the most players of an event started (0x823A0178, 0x82432660).
    pub const RIDERS_IN_EVENT: &str = "NumRidersInEvent_Track";
    /// Index 0x28, scope 0: a join adds the event's entry fee.
    pub const EVENT_DROP_COST: &str = "EventDropCost_Track";
    /// Index 0x29, scope 0: a join or create adds the joined count (+0x404).
    pub const PARTICIPATING: &str = "NumParticipatingEvents_Track";
    /// The stat a join adds to, named by the shown drop's peak (`GlobalEvent%u`, 0x8242A184…0x8242A224).
    pub const GLOBAL_EVENT: &str = "GlobalEvent";
}

/// The manager's requests in flight.
#[derive(Debug, Default)]
pub struct Requests {
    pub(super) join: Option<Pending<JoinEvent>>,
    start: Option<Pending<StartCompeting>>,
    post: Option<Pending<PostResult>>,
    ping: Option<Pending<TimingPing>>,
    pub(super) create: Option<Pending<ssx_ridernet_proto::liveevents::CreateEvent>>,
    /// The joined posts (0x8245DDF8 → 0x8245B4D8) with their event and the post they replace.
    walls: Vec<(Pending<PostToWall>, EventId, u32)>,
    /// The starts' notices (0x824533A8), polled until they end; their answers go to the no-op callback 0x82451930.
    pub(super) notices: Vec<Pending<PostNotification>>,
}

/// The create's and the join's local and server codes (0x8243B320 / 0x8243A6F0 payloads).
fn join_code(blaze: u32) -> i32 {
    match blaze {
        0x0002_0800 => 2,
        0x000B_0800 => 1,
        0x001E_0800 => 3,
        _ => 4,
    }
}

/// The status word a callback gets for an end without an answer: a refusal's Blaze code, `ERR_TIMEOUT` for the
/// timeout, `SDK_ERR_RPC_SEND_FAILED` for a request that did not fit the send buffer.
// PORT(choice): the port's transport ends that have no Blaze code (offline, an answer that breaks its type, a request
// not in flight) hand the callback ERR_SYSTEM (0x40010000), the code the service's own refusals carry. The console's
// BlazeSDK handed its own connection codes there; the callbacks test only "0 or not" and the codes named in them.
pub(super) fn status(e: &OnlineError) -> u32 {
    match e {
        OnlineError::Refused(a) => a.code.blaze_code(),
        OnlineError::TimedOut => ssx_ridernet_proto::error::ERR_TIMEOUT,
        OnlineError::SendFailed => ssx_ridernet_proto::error::SDK_ERR_RPC_SEND_FAILED,
        OnlineError::Offline | OnlineError::InvalidAnswer(_) | OnlineError::UnknownRequest => {
            ssx_ridernet_proto::error::ERR_SYSTEM
        }
    }
}

impl LiveEvents {
    /// The record and flags of the drop screen's branch of an event on the drop alone (0x82426C18 clears +0x3F8 and
    /// +0x3FA, `0x82426C50 stb r8,0x3f8(r9)`, `0x82426C5C stb r6,0x3fa(r7)`, copies the entry to +0x20 and sets +0x3FD
    /// at `0x82426F30`), so a run started after a selection sends `RES` 0. The whole selection with its values is
    /// [`LiveEvents::select_node`] / [`LiveEvents::show_drop`].
    pub fn select(&mut self, entry: Entry) {
        self.ready = false;
        self.charge = false;
        self.record = Some(entry);
        self.shown = true;
    }

    /// The record's event (+0x234; 0 without a record).
    pub fn event(&self) -> Option<EventId> {
        self.record.as_ref().map(|r| r.event)
    }

    /// The record's event, once the player has entered it.
    pub fn entered_event(&self) -> Option<EventId> {
        let r = self.record.as_ref()?;
        // (a watcher is in the event's chat as its riders are, `watch`)
        (r.joined || self.entered == Some(r.event) || self.watch.on).then_some(r.event)
    }

    /// 0x8242B580: the record's event joined (`joinEvent`, 10 000 ms), the busy icon's count of kind 0 one more.
    pub fn join(&mut self, p: &mut Parts<'_>) {
        let Some(event) = self.event() else { return };
        match online::send::<JoinEvent>(p.online, &EventRequest { event }) {
            Ok(pending) => self.requests.join = Some(pending),
            Err(e) => self.notes.push(format!("liveevents: join not sent: {e}")),
        }
        self.messages.push(Message::Busy(true));
    }

    /// 0x82429FC8: the busy count one less; joined — the joined post (no score, no post replaced), the stats (by
    /// `WINC.SCID`, the custom one for an event not public, the TRACK ones with the fee and the joined count,
    /// `GlobalEvent%u` of the shown drop's peak) and code 0; already joined (0xC0800) code 0 alone; else the error's
    /// code and the create state 2. Code 0 clears +0x3FF.
    /// No credit moves.
    fn join_answer(&mut self, p: &mut Parts<'_>, end: Result<Empty, OnlineError>) {
        let switched = std::mem::take(&mut self.switch.joining);
        if !switched {
            self.messages.push(Message::Busy(false));
        }
        let code = match end {
            Ok(_) => {
                self.joined(p);
                0
            }
            Err(e) if status(&e) == 0x000C_0800 => 0,
            Err(e) => {
                if !switched {
                    self.create_state = 2;
                }
                join_code(status(&e))
            }
        };
        if code == 0 {
            self.notice = false;
            self.entered = self.event();
        }
        if switched {
            return self.switch_joined(p, code == 0);
        }
        self.messages.push(Message::JoinResult(code));
    }

    fn joined(&mut self, p: &mut Parts<'_>) {
        let Some(r) = self.record.clone() else { return };
        self.post_joined(p, &r, None, NONE);
        match r.score {
            ScoreId::Time => p.profile.add_persistent_stat(stat::COMPETED_RACE, 1),
            ScoreId::Views => p.profile.add_persistent_stat(stat::COMPETED_TRICK, 1),
            ScoreId::Descended => p.profile.add_persistent_stat(stat::COMPETED_SURVIVE, 1),
        }
        if !r.public {
            p.profile.add_persistent_stat(stat::COMPETED_CUSTOM, 1);
        }
        self.messages.push(Message::TrackStat { name: stat::EVENT_DROP_COST, n: r.fee() });
        self.count_joined();
        // 0x8242A184…0x8242A224: "GlobalEvent" + "%u" (0x8201E430, 0x8201E43C) of `UiDrop_Peak` of the shown drop
        // (+8, 0x82EAC9B0), the persistent stat's int add by name (0x82587F10, scope 2)
        if self.selected.valid() {
            let peak = p.drops.peak(self.selected.key());
            p.profile.add_persistent_stat(&format!("{}{peak}", stat::GLOBAL_EVENT), 1);
        } else {
            // PORT(choice): a join with no shown drop at +8 adds no GlobalEvent%u. On the console the join comes from
            // the equipment screen (FEJoinCurrentEventMessage 0x430CBFC1 from 0x825FB660) after the drop screen kept
            // its valid handle at +8 (0x82426CC4…0x82426CE8); UiDrop_Peak 0x82EAC9B0 on the reset's invalid handle
            // finds no attribute (0x8313E240 returns 0 at 0x8313E250) and reads a ge_drop through the handle's +0x10
            // (0x82EACA08…0x82EACA24).
            self.notes.push("liveevents: the join's GlobalEvent%u: no drop shown at +8".into());
        }
    }

    /// 0x8242A15C-0x8242A180 (a join; a create's 0x8242A300 alike): the joined count (+0x404) one more, then added to
    /// the TRACK stat `NumParticipatingEvents_Track` (0x29).
    pub(super) fn count_joined(&mut self) {
        self.joined_count = self.joined_count.saturating_add(1);
        // PORT(choice): a joined count below 0 adds 0 to the stat. 0x82423550 takes one off the count for every last
        // call (202), also of an event joined in an earlier session or never joined, so it can fall below 0; the
        // console handed the count's 32 bits to the stats' unsigned saturating add (0x82587FDC-0x82587FFC), which
        // turns a negative count into 0xFFFFFFFF. The count itself moves as the console's, saturating at the int's
        // ends instead of wrapping (2³¹ last calls away).
        let n = u32::try_from(self.joined_count).unwrap_or(0);
        self.messages.push(Message::TrackStat { name: stat::PARTICIPATING, n });
    }

    /// 0x8241D4B0 (vtable +0x0C, the race start: the FE's handler 0x82399DA8 of MsgTriggerRaceStart, id 0x2E3AFE29):
    /// the result reset, the pot, share and players shown, the leader cleared, the leaderboard compact, the score kind,
    /// the latches (+0x3F9, +0x3FA 0 at 0x8241D5D4, +0x3FB 1 at 0x8241D5E0) and the HUD's leader and ghost values reset
    /// (0x8241CB00). So +0x3FB is 1 from a run's race start to the ride's end, and only a restart copies it into `RES`.
    pub fn race_start(&mut self, p: &mut Parts<'_>) {
        self.result = None;
        let v = &mut *p.values;
        // (without a record the constructor's empty entry: all 0, `SCID` 0)
        let (pool, share, players, score) =
            self.record.as_ref().map_or((0, 0, 0, ScoreId::Time), |r| (r.pool, r.share, r.players, r.score));
        set_pot(v, pool);
        v.set_int(ui::USER_POT_SHARE, share as i32);
        // 3.02's TU2 0x823F6308 shows `H2HM` (+0x26C) with the H2H flag, `PCNT` (+0x268) otherwise
        let players = match self.record.as_ref() {
            Some(r) if self.h2h_record(r) => r.h2h_members,
            _ => players,
        };
        v.set_int(ui::NUM_USERS, players as i32);
        v.set_bool(ui::IS_EVENT_FINISHED, false);
        v.set_str(ui::LEADER_GAMERTAG, "");
        v.set_int(ui::LEADER_SCORE, -1);
        v.set_bool(ui::LEADERBOARD_COMPACT, true);
        v.set_int(ui::SCORE_ID, score_kind(score));
        self.ended = false;
        self.charge = false;
        self.charge_latch = true;
        v.set_int(ui::HUD_PLAYER_RANK, 0);
        for id in [ui::HUD_LEADER_NAME, ui::HUD_LEADER_TIME, ui::HUD_GHOST1_NAME, ui::HUD_GHOST1_TIME] {
            v.set_str(id, "");
        }
        v.set_int(ui::HUD_GHOST1_RANK, 0);
        v.set_str(ui::HUD_GHOST2_NAME, "");
        v.set_str(ui::HUD_GHOST2_TIME, "");
        v.set_int(ui::HUD_GHOST2_RANK, 0);
    }

    /// 0x824285C0 (the message 0xB0E2239A in the manager's game mode 3): 2 (a `doRestart`) copies the latch +0x3FB into
    /// the charge +0x3FA (`0x82428620`, `0x82428624`) and cleans up; 5 (the level left) cleans up, renews the cache's
    /// subscriptions and clears +0x3FC.
    pub fn gameplay_state(&mut self, p: &mut Parts<'_>, state: i32) {
        if !p.event_mode {
            return;
        }
        match state {
            2 => {
                self.charge = self.charge_latch;
                self.cleanup(p);
                self.switch_apply();
            }
            5 => {
                self.cleanup(p);
                self.watch = Default::default();
                self.switch_left();
                self.cache.renew_after_level();
                self.in_event_level = false;
            }
            _ => {}
        }
    }
}

/// 0x8241C0D8: UI 0x193's score kind for `WINC.SCID` (0, 1, 2; -1 for another, which the protocol does not carry).
pub(super) fn score_kind(score: ScoreId) -> i32 {
    match score {
        ScoreId::Time => 0,
        ScoreId::Views => 1,
        ScoreId::Descended => 2,
    }
}

/// UI 0x179 `LIVEEVENT_PotSize`: the 64-bit setter 0x8239FED8 with the pot (+0x260, an int64; 0x8241D4B0 at
/// `0x8241D508`, 0x82426C18 at `0x82427C28`, the sums of 0x82428298 / 0x82428468 at `0x824283F4` / `0x82428554`).
pub(super) fn set_pot(v: &mut crate::game::values::UiValues, pool: i64) {
    v.set_long(ui::POT_SIZE, pool);
}

impl LiveEvents {
    /// 0x8242F050 (vtable +0x2C, the online ride's start): the event's brackets subscribed, records 3 (last call) and 4
    /// (the end) installed, the cache told to call the manager (+0x9C3DC), the followed events made the event
    /// (0x82413928) and `startCompeting` sent with `RES` = +0x3FA. (The ghost spawner's 0x82500DA8 is the ghosts'.)
    pub fn start_ride(&mut self, p: &mut Parts<'_>) {
        let Some(event) = self.event() else { return };
        if self.watch.on {
            return self.watch_start(p);
        }
        self.switch.rode = true;
        self.cache.no_completion.send::<SubscribeBrackets>(p.online, event, &mut self.notes);
        self.last_call_note = Some(p.notifications.subscribe(lane::LAST_CALL));
        self.over_note = Some(p.notifications.subscribe(lane::OVER));
        self.heat_subscribe(p);
        self.cache.listener = true;
        self.cache.set_active(event);
        let request = StartCompetingRequest { event, unk_res: self.charge };
        match online::send::<StartCompeting>(p.online, &request) {
            Ok(pending) => self.requests.start = Some(pending),
            Err(e) => self.notes.push(format!("liveevents: start not sent: {e}")),
        }
        // the rows into the spawner's entries (the provider 0xDB8C2089's `GhostSpawner`, 0x8242F314…0x8242F33C)
        self.roster_copies = self.roster_copies.wrapping_add(1);
    }

    /// 0x8242D6D0: the answer's copies into the cache (0x82413830) and the record, the brackets followed (0x82417920),
    /// the leader, UI 0x17D / 0x17F / 0x18D / 0x18E, the bracket rows, the leaderboard's switches by `ESET` 0x1000,
    /// the player's game-state value 0x2C cleared by `ESET` 0x4000, UI 0x121; then with `COST` 0 or `RES` clear the
    /// leader's ghost or the timing ping (0x82422970, `0x8242DD68`), else `min(bank, COST)` taken from the bank and a
    /// save (0x82422558, `0x8242DD54`) and no 0x82422970 (`0x8242DD58 b 0x8242dd6c`), so +0x3F8 stays clear; the start's
    /// notice ([`Self::notify_started`], 0x8242DDBC); the stat 0x27 raised to the players. On an error +0x3F8 alone
    /// (`0x8242D6F4 bne`, `0x8242DE4C`): no notice.
    fn start_answer(&mut self, p: &mut Parts<'_>, end: Result<CompetingState, OnlineError>) {
        let state = match end {
            Ok(state) => state,
            Err(e) => {
                self.notes.push(format!("liveevents: start refused: {e}"));
                self.ready = true;
                return;
            }
        };
        let Some(mut r) = self.record.take() else { return };
        self.cache.update(r.event, &state);
        self.cache.follow(p.online, p.notifications, Some(r.event));
        r.pool = state.pool;
        r.players = state.players;
        r.best = brackets::raw(state.user.best_score);
        r.bracket = brackets::raw(state.user.bracket);
        r.share = state.user.share;
        r.unk_natt = state.user.unk_natt;
        // 3.02's +0x26C (`TU2 0x82400628`…`0x8240062C`); the disc's answer has no `H2HM`
        r.h2h_members = state.h2h_members.unwrap_or(0);
        let h2h = self.h2h_record(&r);
        if let Some(l) = brackets::leader(r.ascending, &state.brackets, r.best) {
            let name = l.name.as_ref().map(|n| n.as_str().to_owned()).unwrap_or_default();
            self.leader = Leader { name, ghost: l.ghost, score: brackets::raw(l.score) };
        }
        let v = &mut *p.values;
        v.set_int(ui::USER_BEST, r.best as i32);
        v.set_int(ui::USER_BRACKET, r.bracket as i32);
        v.set_int(ui::PREV_BEST, r.best as i32);
        v.set_int(ui::PREV_RANK, r.bracket as i32);
        let own = p.me.map(|m| m.name.as_str().to_owned()).unwrap_or_default();
        // (3.02's rows TU2 0x823F65E8 return at once with the H2H flag: the heat's rows are the heat's)
        if !h2h {
            super::board::publish_rows(v, &state.brackets, r.bracket, r.best, &own);
        }
        if r.settings.contains(EventSetting::HideLeaderboard) {
            v.set_bool(ui::HUD_LEADERBOARD_IS_ACTIVE, false);
            v.set_bool(ui::LEADERBOARD_ENABLED, false);
        } else {
            v.set_bool(ui::HUD_LEADERBOARD_IS_ACTIVE, true);
            v.set_bool(ui::LEADERBOARD_ENABLED, true);
            v.set_bool(ui::LEADERBOARD_COMPACT, false);
        }
        if r.settings.contains(EventSetting::DisallowRewind) {
            self.messages.push(Message::PlayerStateValue { index: 0x2C, value: 0 });
        }
        v.set_bool(ui::HUD_RACE_STARTED, true);
        // 0x8242DC84: BigWorld's session (0x82422760)
        self.bigworld_start(p, &r);
        if r.ride_cost < 1 || !self.charge {
            self.leader_or_ping(p, &r);
        } else {
            // 3.02 charges no `COST` with the H2H flag (`TU2 0x824008CC`…`0x824008F0`); the save follows either way
            if !h2h {
                let bill = u32::try_from(p.profile.credits().clamp(0, i64::from(u32::MAX))).unwrap_or(u32::MAX);
                let amount = bill.min(r.ride_cost as u32);
                super::fee::credit(p.profile, p.values, -(amount as i32), false, true);
            }
            self.messages.push(Message::Save);
        }
        // 0x8242DD6C, where both branches meet: the start's notice to the friends online, before the stat 0x27
        // (0x8242DDC0…0x8242DE30)
        self.notify_started(p, r.event);
        let players = state.players;
        self.record = Some(r);
        raise_riders(p.profile, players);
    }

    /// 0x8242DD6C…0x8242DDBC → 0x824533A8: `LiveEventStartedCompeting` (vtable 0x8213B43C) with `EID` +0x08 the record's
    /// event (+0x234, `lwz r4,0x234(r10)` at 0x8242DDB4) and `CHID` +0x0C UI 0xA7 read as a u32 (`li r5,0xa7`,
    /// 0x823A0128 at 0x8242DD78), in an `ActivityRequest` of `TYPE` 0x404 (0x824533E0) whose `TGTS` 0x82452598 fills
    /// (the friends of status 2), sent by 0x82452E40 as `postNotification` (component 0x81, command 0xE, 10 000 ms)
    /// with the callback 0x82451930, a `blr`: nothing reads the answer.
    fn notify_started(&mut self, p: &mut Parts<'_>, event: EventId) {
        let notice = LiveEventStartedCompeting { event, character: p.values.int(CHARACTER_KEY).cast_unsigned() };
        let request = NoticeRequest { notice, targets: p.friends.post_targets() };
        match online::send::<PostNotification>(p.online, &request) {
            Ok(pending) => self.requests.notices.push(pending),
            Err(e) => self.notes.push(format!("liveevents: the start's notice not sent: {e}")),
        }
    }

    /// 0x82422970 with 0: a leader with a ghost (+0x2AC above 0, `ble` at 0x824229E4), `ESET` without 0x800
    /// (0x824229F0…0x82422A0C) and not a survive event (+0x238 not 2, 0x82422A18): the leader's ghost loaded first
    /// ([`Message::LeaderGhost`]; the ride's, whose end pings), else the timing ping at once (0x82422BD8). 3.02's TU2
    /// 0x823F9100 tests `ESET` 0x20000 too, the bit alone (`TU2 0x823F9128`…`0x823F9130`): a head-to-head event pings at
    /// once.
    fn leader_or_ping(&mut self, p: &mut Parts<'_>, r: &Entry) {
        let heat = self.executable.runs_head_to_head() && r.settings.contains(EventSetting::HeadToHead);
        if let Some(ghost) = self.leader.ghost
            && !heat
            && !r.settings.contains(EventSetting::HideLeaderGhost)
            && r.score != ScoreId::Descended
        {
            self.messages.push(Message::LeaderGhost { ghost, name: self.leader.name.clone() });
            return;
        }
        self.send_ping(p, r.event);
    }

    /// 0x8241C6E0 for the record's event (the leader ghost's end calls it).
    pub fn ping(&mut self, p: &mut Parts<'_>) {
        if let Some(event) = self.event() {
            self.send_ping(p, event);
        }
    }

    /// 0x8241C6E0: `timingPing` for the event, the round trip's timer restarted.
    fn send_ping(&mut self, p: &mut Parts<'_>, event: EventId) {
        match online::send::<TimingPing>(p.online, &EventRequest { event }) {
            Ok(pending) => self.requests.ping = Some(pending),
            Err(e) => self.notes.push(format!("liveevents: ping not sent: {e}")),
        }
        self.timing.sent(self.clock_ms);
    }

    /// 0x8241C4E0: on an answer the estimate (`TREM` − half the round trip); in any case the ride may spawn.
    fn ping_answer(&mut self, end: Result<TimingPingResponse, OnlineError>) {
        if let Ok(t) = end {
            self.timing.answered(t.remaining_ms, self.clock_ms);
        }
        self.ready = true;
    }
}

/// The FE manager's +0xA0 (0x82402000) with (amount, earned, shown) ([`crate::game::bank::credit`]): a payout's credit
/// (3.02's heat results' `POUT`). A fee's goes through [`super::fee::credit`].
pub(super) fn fe_credit(p: &mut Parts<'_>, amount: i32, earned: bool, shown: bool) {
    crate::game::bank::credit(p.profile, p.values, amount, earned, shown);
}

/// 0x8242D6D0's end: the stat 0x27 (scope 2) set to the event's players when below (0x823A0178, 0x82432660).
fn raise_riders(profile: &mut ssx_assets::career::Profile, players: u32) {
    let key = ssx_formats::attrib::fnv1(stat::RIDERS_IN_EVENT.as_bytes());
    let current = profile.stats.records.get(&key).map_or(0, |r| r.value);
    if current < players {
        profile.add_persistent_stat(stat::RIDERS_IN_EVENT, players - current);
    }
}

/// `UiDrop_EventType` of the record's generated drop (manager+0x220, the entry's +0x200: X14 erratum (a)); none when the
/// class has no collection of it.
fn entry_drop_type(p: &Parts<'_>, r: &Entry) -> Option<u32> {
    p.drops.record(r.drop.key()).map(|e| e.event_type as u32)
}

/// UI 0x1B2 / 0x1B3 / 0x18C: the post's end (completed, successful, its code).
fn post_state(v: &mut crate::game::values::UiValues, successful: bool, code: u32) {
    v.set_bool(ui::POST_COMPLETED, true);
    v.set_bool(ui::POST_SUCCESSFUL, successful);
    v.set_int(ui::POST_RESULT, code as i32);
}

impl LiveEvents {
    /// 0x8242EB80 (the ride's end, vtable +0x18; the results 0xD157D318 → 0x82399C80 call it in game mode 3): unless
    /// 0x8242EE98 ended it (+0x3F9) — the latch +0x3FB cleared, UI 0x123 off, the result made (0x82436218) and shown
    /// (0x8242AFB0); a result that beats the best goes to the ghost upload or the post (0x824291F0), else the post
    /// ends at once (UI 0x1B2 / 0x1B3 set, 0x18C 0); the XP (0x8242DE60); the record's game-state value (0x824AC960
    /// with the drop's copy 0x824127D0 of +0x220); the ride may not spawn (+0x3F8); the record handed on (0x824384F8)
    /// and the leader ghost's cleanup (0x824228F0, the ghosts'). `drop_type` is `UiDrop_EventType` of the launched drop
    /// (FE+0xFB8, which 0x824291F0 reads). Returns the XP for `Results_AddRiderXp` (0x8238DC18), which 0x8242DE60
    /// calls; none when the hook ended before it.
    ///
    /// 3.02's TU2 0x82401150: after the result is shown the heat's `PLAYER_FINISHED` with the score (-1 for a score
    /// of 0; TU2 0x823F5CA0 sends only with the H2H flag); a result that does not beat the best ends the post at once
    /// only without `ESET` 0x20000 (the bit alone, TU2 0x82401298); the run's XP (TU2 0x82400A08) only without the H2H
    /// flag (TU2 0x82401304).
    pub fn finished(
        &mut self,
        p: &mut Parts<'_>,
        record: &EventResult,
        drop_type: u32,
        ride: RideEnd,
        bounds: XpBounds,
    ) -> Option<i32> {
        if self.ended {
            return None;
        }
        self.charge_latch = false;
        p.values.set_bool(ui::HUD_RANK_IS_ACTIVE, false);
        let r = self.record.clone()?;
        let result = ride_result(r.score, record, self.h2h_record(&r));
        self.result = Some(result);
        self.show_result(p, &r, result);
        let tu302 = self.executable.runs_head_to_head();
        if tu302 {
            let data = if result.score == 0 { NONE } else { result.score };
            self.heat_send(p, PlayerState::Finished, data);
        }
        if beats(r.ascending, result.score, r.best) {
            self.upload_or_post(p, drop_type);
        } else if !(tu302 && r.settings.contains(EventSetting::HeadToHead)) {
            post_state(p.values, true, 0);
        }
        let entry_type = entry_drop_type(p, &r);
        let xp = if !tu302 {
            Some(super::ride_end::ride_xp(bounds, r.players, r.bracket, entry_type, ride))
        } else if self.h2h_record(&r) {
            None
        } else {
            let bracket = self.run_bracket(&r, result.score);
            Some(super::ride_end::ride_xp_302(bounds, r.players, bracket, entry_type, ride))
        };
        match entry_type {
            Some(t) => {
                if let Some(code) = super::ride_end::record_code(t, result.score, r.best, self.leader.score) {
                    self.messages.push(Message::PlayerStateValue { index: 0x55, value: code });
                }
            }
            None => self.notes.push(format!("liveevents: the record's drop {:#010x} has no collection", r.drop.key())),
        }
        self.ready = false;
        self.bigworld_leave();
        let attrib = |key| p.profile.attribs.get(&key).copied().unwrap_or(0);
        let (bill, earn, mpur) = (attrib(ATTRIB_CREDITS), attrib(ATTRIB_EARNED), attrib(ATTRIB_MPUR));
        self.notes.push(super::ride_end::telemetry(&result, bill, earn, mpur));
        xp
    }

    /// 0x8242EE98 (the other end, vtable +0x20; the failed results 0x8E48348C → 0x82396070 call it in game mode 3):
    /// +0x3F9 set, the latch cleared, UI 0x123 off, the leader ghost's cleanup (0x824228F0, the ghosts'), the result
    /// made and shown; a race or trick event ends the post at once and returns (no XP); a survive event posts a result
    /// that beats the best with no ghost (0x82430738, 0x82426AC0) or ends the post at once, then the XP (0x8242DE60)
    /// and the ride may not spawn. Returns the XP for `Results_AddRiderXp` (0x8238DC18).
    ///
    /// 3.02's TU2 0x82401428 first sends the heat's `PLAYER_FINISHED` with -1 (TU2 0x823F5CA0, only with the H2H flag);
    /// its run XP is TU2 0x82400A08's (the bracket of the result in the held list).
    pub fn ended(&mut self, p: &mut Parts<'_>, record: &EventResult, ride: RideEnd, bounds: XpBounds) -> Option<i32> {
        let tu302 = self.executable.runs_head_to_head();
        if tu302 {
            self.heat_send(p, PlayerState::Finished, NONE);
        }
        self.ended = true;
        self.charge_latch = false;
        self.bigworld_leave();
        p.values.set_bool(ui::HUD_RANK_IS_ACTIVE, false);
        let r = self.record.clone()?;
        let result = ride_result(r.score, record, self.h2h_record(&r));
        self.result = Some(result);
        self.show_result(p, &r, result);
        if r.score != ScoreId::Descended {
            post_state(p.values, true, 0);
            return None;
        }
        if beats(r.ascending, result.score, r.best) {
            self.post(p, -1);
        } else {
            post_state(p.values, true, 0);
        }
        let xp = if tu302 {
            let bracket = self.run_bracket(&r, result.score);
            super::ride_end::ride_xp_302(bounds, r.players, bracket, entry_drop_type(p, &r), ride)
        } else {
            super::ride_end::ride_xp(bounds, r.players, r.bracket, entry_drop_type(p, &r), ride)
        };
        self.ready = false;
        Some(xp)
    }

    /// 0x8242AFB0: UI 0x186 the score (-1 for a failed run of a race or trick event), the post not completed and its
    /// code 0; unpaused the results screen's message, paused UI 0x188.
    fn show_result(&mut self, p: &mut Parts<'_>, r: &Entry, result: RideResult) {
        let shown = if r.score != ScoreId::Descended && result.failed { NONE } else { result.score };
        p.values.set_int(ui::CURRENT_SCORE, shown as i32);
        p.values.set_bool(ui::POST_COMPLETED, false);
        p.values.set_int(ui::POST_RESULT, 0);
        if self.paused {
            p.values.set_bool(ui::ENDED_WHILE_PAUSED, true);
        } else {
            self.messages.push(Message::ShowResultsScreen);
        }
    }

    /// 0x824291F0: in game state 6 a drop of event type 3 or 4 posts without a ghost; another uploads its ghost first
    /// (the ghost controller's 0x824B5900 with the time left, [`super::ghost_task`], whose end is
    /// [`LiveEvents::ghost_uploaded`]); in another state the post ends with code 2. 3.02's TU2 0x823FDE70 posts without
    /// a ghost with the H2H flag too (TU2 0x823FDED4…0x823FDEF8).
    fn upload_or_post(&mut self, p: &mut Parts<'_>, drop_type: u32) {
        if self.game_state != 6 {
            self.ghost_uploaded(p, 2, None);
            return;
        }
        if drop_type == 3 || drop_type == 4 || self.head_to_head() {
            self.ghost_uploaded(p, 0, None);
            return;
        }
        self.start_ghost_task();
        // PORT(choice): without a session user (`RiderNet::me` none: signed out during the ride) the user header's name
        // is empty and the upload is sent as any request without a session is. The console's 0x82434818 read the hub's
        // local user (`*(0x8289E780())+0x48`) without a test, which a signed-in hub always has.
        let name = p.me.map(|u| u.name.as_str().to_owned()).unwrap_or_default();
        self.messages.push(Message::UploadGhost { score: self.result.map_or(NONE, |r| r.score), name });
    }

    /// The results' repost (`FERepostResultsMessage` {3, drop} → 0x82383AB8 → 0x824291F0 with the message's drop key):
    /// the upload or the post again, by the drop's `UiDrop_EventType` (0x82EABDA0 of the key). No count limits it: the
    /// dialog offers it again after each failed post.
    pub fn repost(&mut self, p: &mut Parts<'_>, drop: u32) {
        // PORT(choice): a drop the class does not hold is not reposted (a note); the console's `UiDrop_EventType`
        // reads the key's collection without a test, as the flow's drop (+0x7470) is the event level's loaded drop.
        let Some(event_type) = p.drops.record(drop).map(|e| e.event_type) else {
            self.notes.push(format!("liveevents: no repost: the class holds no drop {drop:#010x}"));
            return;
        };
        self.upload_or_post(p, u32::try_from(event_type).unwrap_or(u32::MAX));
    }

    /// 0x82428690: the ghost upload's end — status 0 with a score posts with the ghost (its result's first word),
    /// else the post ends with the status as its code.
    pub fn ghost_uploaded(&mut self, p: &mut Parts<'_>, status: u32, ghost: Option<i32>) {
        let score = self.result.map_or(NONE, |r| r.score);
        if status == 0 && score != NONE {
            self.post(p, ghost.unwrap_or(-1));
            return;
        }
        post_state(p.values, false, status);
    }

    /// 0x82426AC0: `postResult` {`EID`, `SCRE` +0x308, `FLAG` 1 unless +0x314, `GHST`}, 10 000 ms.
    fn post(&mut self, p: &mut Parts<'_>, ghost: i32) {
        let (Some(event), Some(result)) = (self.event(), self.result) else { return };
        let request = PostResultRequest { event, score: result.score, unk_flag: !result.failed, ghost };
        match online::send::<PostResult>(p.online, &request) {
            Ok(pending) => self.requests.post = Some(pending),
            Err(e) => self.notes.push(format!("liveevents: result not posted: {e}")),
        }
    }
}

impl LiveEvents {
    /// 0x82425C68: the answer's copies into the cache and the record, the next bracket (0x8241DF30, from the best
    /// before the answer's), then the answer's user values, UI 0x17D / 0x17F / 0x183 / 0x173 / 0x172 / 0x170, the post
    /// successful and the joined post replacing the event's last one; refused, the post failed with the code. A save
    /// in any case.
    fn post_answer(&mut self, p: &mut Parts<'_>, end: Result<CompetingState, OnlineError>) {
        match end {
            Ok(state) => self.posted(p, state),
            Err(e) => {
                self.notes.push(format!("liveevents: result refused: {e}"));
                post_state(p.values, false, status(&e));
            }
        }
        self.messages.push(Message::Save);
    }

    fn posted(&mut self, p: &mut Parts<'_>, state: CompetingState) {
        let Some(mut r) = self.record.take() else { return };
        self.cache.update(r.event, &state);
        r.players = state.players;
        r.pool = state.pool;
        let own = p.me.map(|m| m.name.as_str().to_owned()).unwrap_or_default();
        self.project(p.values, &mut r, &state.brackets, &own);
        r.unk_natt = state.user.unk_natt;
        r.bracket = brackets::raw(state.user.bracket);
        r.best = brackets::raw(state.user.best_score);
        r.joined = state.user.joined;
        r.share = state.user.share;
        let v = &mut *p.values;
        v.set_int(ui::USER_BEST, r.best as i32);
        v.set_int(ui::USER_BRACKET, r.bracket as i32);
        v.set_int(ui::USER_POT_SHARE, r.share as i32);
        v.set_int(ui::NEXT_BRACKET, self.next.bracket as i32);
        v.set_int(ui::NEXT_BRACKET_SCORE, self.next.score as i32);
        v.set_int(ui::NEXT_BRACKET_EARNINGS, self.next.earnings as i32);
        post_state(v, true, 0);
        self.post_joined(p, &r, brackets::raw(state.user.best_score).into(), r.post);
        self.record = Some(r);
    }

    /// 0x8241E130 (from the bracket handler 0x82417160 through the thunk 0x82383C40; 3.02's TU2 0x823F6CC8 from TU2
    /// 0x823F0598 through TU2 0x82392820): a notification 200 of the record's event (+0x234) goes to 0x8241DF30 (TU2
    /// 0x823F6B68, [`LiveEvents::project`]) on both images.
    pub(super) fn ridden_brackets(&mut self, p: &mut Parts<'_>, b: &ssx_ridernet_proto::notifications::EventBrackets) {
        let Some(mut r) = self.record.take() else { return };
        if r.event == b.event {
            let own = p.me.map(|m| m.name.as_str().to_owned()).unwrap_or_default();
            self.project(p.values, &mut r, &b.brackets, &own);
        }
        self.record = Some(r);
    }

    /// 0x8241DF30: the bracket of the record's best (+0x270), the bracket rows (0x8241D800); within the brackets the
    /// share (+0x278, UI 0x183) and the next bracket (UI 0x173 / 0x172 / 0x170); UI 0x17F. 3.02's TU2 0x823F6B68
    /// first keeps the record's `EID` at +0x304 and a copy of the list at +0x308 (TU2 0x823F6B88, TU2 0x823F6B94).
    pub(super) fn project(
        &mut self,
        v: &mut crate::game::values::UiValues,
        r: &mut Entry,
        list: &[BracketInfo],
        own: &str,
    ) {
        if self.executable.runs_head_to_head() {
            self.held_brackets = Some((r.event, list.to_vec()));
        }
        r.bracket = brackets::bracket_of(r.ascending, list, r.best);
        // (3.02's rows TU2 0x823F65E8, called from TU2 0x823F6B68, return at once with the H2H flag: +0x435 and
        // +0x24C bit 0x20000 at TU2 0x823F65F4…0x823F6624; UI 0x1A6 / 0x1A7 hold the heat's rows then)
        if !self.h2h_record(r) {
            super::board::publish_rows(v, list, r.bracket, r.best, own);
        }
        if let Some(b) = usize::try_from(r.bracket).ok().and_then(|i| list.get(i)) {
            r.share = b.pot;
            v.set_int(ui::USER_POT_SHARE, r.share as i32);
            let index = usize::try_from(r.bracket).unwrap_or(usize::MAX);
            self.next = brackets::next(r.ascending, list, index, r.best, r.share).unwrap_or_default();
            v.set_int(ui::NEXT_BRACKET, self.next.bracket as i32);
            v.set_int(ui::NEXT_BRACKET_SCORE, self.next.score as i32);
            v.set_int(ui::NEXT_BRACKET_EARNINGS, self.next.earnings as i32);
        }
        v.set_int(ui::USER_BRACKET, r.bracket as i32);
    }

    /// 0x8245DDF8 → 0x8245B4D8: the joined post (0x406: `DROP` the record's `TRCK`, `EID`, `BSCR` a score or none,
    /// `EXPR` its `ENDT`, `EFEE`, `SPRT` its +0x27C) to the player's wall, `FLAG` bit 0 cleared, 10 000 ms, its targets
    /// the friends online at the send (0x82452598 at 0x8245B504); `prev` the post it replaces (+0x280; -1 none).
    pub(super) fn post_joined(&mut self, p: &mut Parts<'_>, r: &Entry, score: Option<u32>, prev: u32) {
        let post = LiveEventJoined {
            drop: r.track,
            event: r.event,
            unk_bscr: score.filter(|&s| s != NONE),
            unk_expr: r.ends_at,
            unk_efee: r.fee(),
            unk_sprt: r.unk_sprt,
        };
        let request = post_request(OutgoingPost::LiveEventJoined(post), p.friends);
        match online::send::<PostToWall>(p.online, &request) {
            Ok(pending) => self.requests.walls.push((pending, r.event, prev)),
            Err(e) => self.notes.push(format!("liveevents: joined post not sent: {e}")),
        }
    }

    /// 0x8245A0A0 (the activity manager's): the post it replaced (r8, `cmpwi -1` at 0x8245A0BC) deleted when there
    /// was one, by the wall's own delete 0x82452F18 at 0x8245A0C8 ([`Wall::delete`]: `deleteWallPosts`, 10 000 ms,
    /// no completion, its pending polled to its end and cancelled with the wall's); an answer (r5 0, 0x8245A0CC) with
    /// its event in the cache (0x824128A8) has its id kept in the entry (+0x260 = r4+8, 0x8245A118; the manager's
    /// copy keeps its own until the next copy).
    fn wall_answer(
        &mut self,
        wall: &mut Wall,
        online: &mut dyn Online,
        event: EventId,
        prev: u32,
        end: Result<PostAnswer, OnlineError>,
    ) {
        if prev != NONE
            && let Some(post) = PostId::new(prev)
        {
            wall.delete(online, post);
        }
        if let Ok(a) = end
            && let Some(e) = self.cache.entries.iter_mut().find(|e| e.event == event)
        {
            e.post = a.post.get();
        }
    }
}

impl LiveEvents {
    /// 0x824259D0: with the event shown its brackets unsubscribed and its competing ended (no completions); records 4,
    /// 2 and 1 cleared, the followed events emptied, the ride may not spawn, the leader ghost's cleanup (0x824228F0,
    /// the ghosts'), the latch cleared.
    pub fn cleanup(&mut self, p: &mut Parts<'_>) {
        if self.watch.on {
            self.watch_cleanup(p);
        } else if self.shown
            && let Some(event) = self.event()
        {
            self.cache.no_completion.send::<UnsubscribeBrackets>(p.online, event, &mut self.notes);
            self.cache.no_completion.send::<EndCompeting>(p.online, event, &mut self.notes);
        }
        self.over_note = None;
        self.heat_unsubscribe();
        self.cache.clear_active();
        self.ready = false;
        self.bigworld_leave();
        self.charge_latch = false;
    }

    /// 0x82423550 (notification 202): the joined count one less; the event's own last call posts `LiveEventLastCall`
    /// with its `SCID`.
    fn last_call(&mut self, event: EventId) {
        self.joined_count = self.joined_count.saturating_sub(1);
        // Docs/architecture/ridernet-events.md §2.7
        // PORT(choice): the last call the service sends the riders of a withdrawn event after its removal notice ends
        // no run of a game that took the notice (its ride ends by the port's message, `removed_notice`); a game that
        // does not read the notice ends the run here as at the event's end. The console had no withdrawal.
        if self.cache.was_removed(event) {
            self.notes.push(format!(
                "liveevents: the last call of removed event {} (its ride ends by the notice)",
                event.get()
            ));
            return;
        }
        if let Some(r) = self.record.as_ref().filter(|r| r.event == event) {
            self.messages.push(Message::LastCall { score: score_kind(r.score) as u32 });
        }
    }

    /// 0x8241E188 (notification 203): the event's own end — its brackets projected (0x8241DF30) and UI 0x169 set.
    fn over(&mut self, p: &mut Parts<'_>, event: EventId, list: &[BracketInfo]) {
        let Some(mut r) = self.record.take() else { return };
        if r.event == event {
            let own = p.me.map(|m| m.name.as_str().to_owned()).unwrap_or_default();
            self.project(p.values, &mut r, list, &own);
            p.values.set_bool(ui::IS_EVENT_FINISHED, true);
        }
        self.record = Some(r);
    }

    /// 0x82422640 (0x823833E8 pausing in game mode 3; the ghost controller's 0x824B53D8 is the ghosts'): +0x401 set.
    pub fn pause(&mut self) {
        self.paused = true;
        self.bigworld_pause(true);
    }

    /// 0x824226D0 (0x823833E8 resuming; 0x824B5400 the ghosts'): +0x401 cleared.
    pub fn resume(&mut self) {
        self.paused = false;
        self.bigworld_pause(false);
    }

    /// The level's frame state switched out of a pause (`FSGameSimulationBE`'s shutdown, at a quit or a restart from
    /// the pause menu): +0x401 cleared, the session of the level that was paused left as it is (it leaves with its
    /// controller).
    // Docs/architecture/ridernet.md §6.1 ("3.02's head-to-head waiting phase")
    // PORT(choice): the port ends the live event manager's pause with the level that paused it. On the console the
    // pause's begin 0x823D2590 pauses the manager through the flow manager (0x823833E8 → 0x82422640: +0x401 = 1; 3.02's
    // TU2 0x82392308 → TU2 0x823F8E60: +0x439), and only the BE step's pause end 0x823D2D40 resumes it (0x824226D0, the
    // one writer of 0 besides the constructor 0x8242F868). A quit or a restart leaves the pause menu with its reasons 5
    // and 0x10 set through the last BE step, and the shutdown 0x823D1198 frees the pause manager, clears FMGameScripting
    // +0x1BC and the score manager's pause (0x824BB8F8) and +0x22, but calls no flow manager: +0x401 stays set, the next
    // session is made paused (0x82422760 at 0x824228CC…0x824228DC; TU2 0x823F9074) and sends no position packet
    // (0x8289EE80 returns while +0x10C5 is set, 0x8289EEB0…0x8289EEB8) until the player pauses and resumes. Two riders
    // who both left a heat through the pause menu met in the next heat and neither was drawn on the other's screen
    // (live event 29, 2026-12-26).
    pub fn level_switched_out(&mut self) {
        self.paused = false;
    }

    /// 0x82423480 (`StateChangedMsg@Online`): the game state kept; state 6 clears +0x3FE, another runs the leader
    /// ghost's cleanup (0x824228F0, the ghosts'); a state below 6 whose previous state (the message's second word) was
    /// 6 sets +0x3FE.
    pub fn state_changed(&mut self, state: i32, previous: i32) {
        self.game_state = state;
        if state == 6 {
            self.ending_notice = false;
        } else {
            self.bigworld_leave();
        }
        if state < 6 && previous == 6 {
            self.ending_notice = true;
        }
    }

    /// 0x8242C148 (each frame): while the event is shown the time left (UI 0x18F), UI 0x168 when it reaches or leaves
    /// 0, the countdown (UI 0x166, both parts) and the meter's state (UI 0x167). 3.02's TU2 0x82401A18 puts the heat's
    /// part between the time left and its writes ([`LiveEvents::heat_tick`]).
    pub(super) fn tick(&mut self, p: &mut Parts<'_>) {
        if !self.shown {
            return;
        }
        let Some(r) = self.record.as_ref() else { return };
        let (ends_at, duration_ms, kind) = (r.ends_at, r.duration_ms, score_kind(r.score));
        let mut left = clock::remaining_ms(ends_at, p.now);
        if self.executable.runs_head_to_head() {
            left = self.heat_tick(p, left, kind);
        }
        p.values.set_int(ui::REMAINING_MS, left as i32);
        let zero = p.values.bool(ui::IS_EVENT_TIME_ZERO);
        if left == 0 && !zero {
            p.values.set_bool(ui::IS_EVENT_TIME_ZERO, true);
        } else if left != 0 && zero {
            p.values.set_bool(ui::IS_EVENT_TIME_ZERO, false);
        }
        let text = clock::countdown(p.loc, left, Style::Both);
        p.values.set_str(ui::REMAINING_TIME_TEXT, text);
        p.values.set_int(ui::REMAINING_TIME_STATE, clock::state(left, duration_ms));
    }

    /// The notifications records 3 and 4 took since the last frame.
    pub(super) fn take_notes(&mut self, p: &mut Parts<'_>) {
        use ssx_ridernet_proto::notifications::Notification;
        while let Some(n) = self.last_call_note.as_mut().and_then(|s| s.take()) {
            if let Notification::EventLastCall(e) = n {
                self.last_call(e.event);
            }
        }
        while let Some(n) = self.over_note.as_mut().and_then(|s| s.take()) {
            if let Notification::EventOver(b) = n {
                self.over(p, b.event, &b.brackets);
            }
        }
    }

    /// The answers the hub's pump hands over this frame, before the cache's tick ([`Self::cache_tick`]).
    pub(super) fn poll(&mut self, p: &mut Parts<'_>) {
        self.watch_poll(p);
        self.switch_poll(p);
        if let Some(Status::Ready(end)) = self.requests.join.map(|r| r.poll(p.online)) {
            self.requests.join = None;
            self.join_answer(p, end);
        }
        if let Some(Status::Ready(end)) = self.requests.start.map(|r| r.poll(p.online)) {
            self.requests.start = None;
            self.start_answer(p, end);
        }
        if let Some(Status::Ready(end)) = self.requests.ping.map(|r| r.poll(p.online)) {
            self.requests.ping = None;
            self.ping_answer(end);
        }
        if let Some(Status::Ready(end)) = self.requests.post.map(|r| r.poll(p.online)) {
            self.requests.post = None;
            self.post_answer(p, end);
        }
        if let Some(Status::Ready(end)) = self.requests.create.map(|r| r.poll(p.online)) {
            self.requests.create = None;
            self.create_answer(p, end);
        }
        let mut ended = Vec::new();
        self.requests.walls.retain(|&(pending, event, prev)| match pending.poll(p.online) {
            Status::Ready(end) => {
                ended.push((event, prev, end));
                false
            }
            Status::Pending => true,
        });
        for (event, prev, end) in ended {
            self.wall_answer(p.wall, p.online, event, prev, end);
        }
        // (0x82451930: an ended notice is dropped, its answer or error unread)
        self.requests.notices.retain(|pending| matches!(pending.poll(p.online), Status::Pending));
    }
}
