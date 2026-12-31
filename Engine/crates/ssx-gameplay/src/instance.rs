//! An instance (`multiplayer.md` §6.1): a drop, a mode and its rules, the riders in it, and each rider's progress by
//! the client's control messages — its look, its level loaded, its intro done, its level left for the equipment
//! (`ClientControl`, §6.2) and its new look after it. Freeride (phase 2) runs from the start and takes riders at any
//! time; a race, trick or survive instance runs rounds (`crate::round`: the lobby, loading, the countdown and its
//! start, the running round with the riders' reports, the results, the rotation's next drop).
// Docs/architecture/net-protocol.md §11, §22

use std::collections::BTreeMap;

use ssx_net_proto::instance::Level;
use ssx_net_proto::{Appearance, ClientControl, InstanceSpec, InstanceState, Mode, PlayerStatus};

use crate::round::{CycleRules, MIN_COUNTDOWN_TICKS, Role, Run};

/// A rider's progress through its control messages, in this order only: joined → dressed → loaded → ready, and from a
/// launched level (dressed, loaded or ready) away → dressed again with its new look. In a round mode `Loaded` and
/// `Ready` are the current round's: the next round takes the riders whose level is up back to dressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Placed in the instance; its look not known yet.
    Joined,
    /// Its look: its launch is set up, its level loading.
    Dressed(Appearance),
    /// Its level is up (the intro runs; a round mode: the rider waits at the start).
    Loaded(Appearance),
    /// Its intro is done: it rides (a round mode: its GO taken at the round's start).
    Ready(Appearance),
    /// It left its level for the equipment screen (the connection stays); its next look comes with its next launch.
    Away,
}

impl Progress {
    pub fn appearance(self) -> Option<Appearance> {
        match self {
            Self::Joined | Self::Away => None,
            Self::Dressed(a) | Self::Loaded(a) | Self::Ready(a) => Some(a),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Joined => "joined",
            Self::Dressed(_) => "dressed",
            Self::Loaded(_) => "loaded",
            Self::Ready(_) => "ready",
            Self::Away => "away",
        }
    }

    /// The status the other players see by the progress alone.
    pub fn status(self) -> PlayerStatus {
        match self {
            Self::Joined => PlayerStatus::Joining,
            Self::Dressed(_) => PlayerStatus::Loading,
            Self::Loaded(_) => PlayerStatus::Intro,
            Self::Ready(_) => PlayerStatus::Riding,
            Self::Away => PlayerStatus::Away,
        }
    }
}

/// Why the server refuses a control message (a correct client never sends one): the connection ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// A message out of the order of its kind.
    Order,
    /// `Ready` (the GO taken) before the round's start, or outside a running round.
    EarlyStart,
    /// A report out of the run's order: a split not after the last, a second finish, anything after the run's end, a
    /// clock that goes back, points outside a trick round.
    ReportOrder,
    /// A report of an execution before the round's start, or before the rider's `Ready`.
    ReportEarly,
    /// A report whose clock exceeds the server's ticks since the round's start (with the slack).
    ReportClock,
    /// A report of an execution later than the server's own time (with the margin).
    ReportFuture,
    /// A report, a start or its acknowledgement from a player who watches the round.
    Spectator,
    /// A report of another instance.
    ReportInstance,
    /// A message of a round that has not begun.
    FutureRound,
    /// A round's message in freeride, which has no rounds.
    NoRounds,
}

impl Refusal {
    pub fn name(self) -> &'static str {
        match self {
            Self::Order => "out of order",
            Self::EarlyStart => "the GO before the round's start",
            Self::ReportOrder => "a report out of the run's order",
            Self::ReportEarly => "a report before the start",
            Self::ReportClock => "a report's clock beyond the ticks since the start",
            Self::ReportFuture => "a report from later than the server's time",
            Self::Spectator => "a spectator's start or report",
            Self::ReportInstance => "a report of another instance",
            Self::FutureRound => "a round that has not begun",
            Self::NoRounds => "a round's message in freeride",
        }
    }
}

/// A refused control message: the rule, and what it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub rule: Refusal,
    pub detail: String,
}

impl Refused {
    pub(crate) fn new(rule: Refusal, detail: impl Into<String>) -> Self {
        Self { rule, detail: detail.into() }
    }
}

impl core::fmt::Display for Refused {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}: {}", self.rule.name(), self.detail)
    }
}

/// What an accepted control message changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    /// The rider's progress changed (its look, its status).
    pub progress: bool,
    /// The standings changed.
    pub standings: bool,
    /// A message of an older round (sent before the client saw the round change): dropped, not refused.
    pub stale: bool,
    /// A report of a run the server's validation invalidated: taken and dropped (the rider rides on).
    pub dropped: bool,
    // world (modworld1)
    /// A re-run's rider said `Loaded` at its start: its run's start (round, tick), the rider's to be told
    /// (`StartAt`).
    pub rerun_start: Option<(u16, u32)>,
}

/// Why a rider was not placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// The instance holds its capacity of riders.
    Full,
    /// The rider is in it already.
    Present,
}

/// A rider of the instance: its progress, its part in the current round and its run.
#[derive(Clone, Debug)]
pub struct Member {
    pub progress: Progress,
    pub role: Role,
    pub run: Run,
    // world (modworld1)
    /// A script froze the rider (`freezeRider`): until it lets go, the rider leaves its level or the round changes.
    pub frozen: bool,
    /// A script restarted the rider's run of the round at its start (`respawnRider`): the server's tick of its GO, its
    /// run's start from then on (the round's start for every other rider) — set once the rider is at its start again
    /// ([`Self::rerun_waits`]).
    pub rerun: Option<u32>,
    /// The rider's run restarts at its start and its client has not said `Loaded` there yet: its re-run's start waits
    /// for it, as a round's start waits for its riders' (the game's restart runs the level start's intro first).
    pub rerun_waits: bool,
    /// The player chose to watch: a spectator of every round until it chooses to ride.
    pub watches: bool,
    /// The player left its place as a rider to watch and has not ridden since: what it sent as a rider before it knew
    /// is out of date, not out of order.
    pub gave_up: bool,
}

/// An instance and its riders (by the server's rider number).
#[derive(Clone, Debug)]
pub struct Instance {
    pub(crate) id: u16,
    pub(crate) spec: InstanceSpec,
    pub(crate) state: InstanceState,
    pub(crate) capacity: usize,
    pub(crate) members: BTreeMap<u16, Member>,
    /// The round's machine (none in freeride).
    pub(crate) cycle: Option<crate::round::Cycle>,
    // world (modworld1)
    /// The scene the scripts set while the level runs (empty: the level's own), every client's.
    pub(crate) scene: ssx_net_proto::scene::Scene,
    // props (modprops1)
    /// The props the scripts placed while the level runs, every client's.
    pub(crate) props: props::Props,
}

impl Instance {
    /// A freeride instance: running from the start (`multiplayer.md` §6.1), at most `capacity` riders.
    pub fn freeride(id: u16, spec: InstanceSpec, capacity: usize) -> Self {
        debug_assert_eq!(spec.mode, Mode::Freeride);
        let members = BTreeMap::new();
        let (scene, props) = (Default::default(), Default::default());
        Self { id, spec, state: InstanceState::Running, capacity, members, cycle: None, scene, props }
    }

    /// A round mode's instance on the rotation's levels (the spec's level is the first round's: drops, and maps since
    /// round net8), in its lobby from `now` (the server's tick).
    pub fn rounds(
        id: u16,
        spec: InstanceSpec,
        capacity: usize,
        rules: CycleRules,
        rotation: Vec<Level>,
        now: u32,
    ) -> Self {
        debug_assert!(spec.mode.has_rounds());
        let cycle = crate::round::Cycle::new(rules, rotation, now);
        let (members, scene, props) = (BTreeMap::new(), Default::default(), Default::default());
        Self { id, spec, state: InstanceState::Lobby, capacity, members, cycle: Some(cycle), scene, props }
    }

    pub fn id(&self) -> u16 {
        self.id
    }

    pub fn spec(&self) -> &InstanceSpec {
        &self.spec
    }

    pub fn state(&self) -> InstanceState {
        self.state
    }

    /// The current round (freeride: 0).
    pub fn round(&self) -> u16 {
        self.cycle.as_ref().map_or(0, |c| c.round)
    }

    /// The round's start tick, once announced.
    pub fn start_tick(&self) -> Option<u32> {
        self.cycle.as_ref().and_then(|c| c.start)
    }

    /// A rider joins. Freeride takes riders at any time while there is room; a round mode's rider who joins once the
    /// round's riders are set watches until the next round.
    pub fn admit(&mut self, rider: u16) -> Result<(), Admission> {
        if self.members.contains_key(&rider) {
            return Err(Admission::Present);
        }
        if self.members.len() >= self.capacity {
            return Err(Admission::Full);
        }
        let role = match self.state {
            InstanceState::Countdown | InstanceState::Running | InstanceState::Results if self.cycle.is_some() => {
                Role::Spectator
            }
            _ => Role::Rider,
        };
        let m = Member {
            progress: Progress::Joined,
            role,
            run: Run::default(),
            frozen: false,
            rerun: None,
            rerun_waits: false,
            watches: false,
            gave_up: false,
        };
        self.members.insert(rider, m);
        Ok(())
    }

    /// A rider leaves (its connection ended); whether it was in the instance. A rider of the running round leaves its
    /// run behind (the standings keep it as left).
    pub fn leave(&mut self, rider: u16) -> bool {
        let left = self.members.remove(&rider);
        if let (Some(m), Some(c)) = (&left, self.cycle.as_mut()) {
            c.left(rider, m);
        }
        left.is_some()
    }

    pub fn progress(&self, rider: u16) -> Option<Progress> {
        self.members.get(&rider).map(|m| m.progress)
    }

    pub fn member(&self, rider: u16) -> Option<&Member> {
        self.members.get(&rider)
    }

    pub fn members(&self) -> impl Iterator<Item = (u16, Progress)> + '_ {
        self.members.iter().map(|(&r, m)| (r, m.progress))
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The status the other players see: away, joining, watching, its round over, else its progress.
    pub fn status(&self, rider: u16) -> Option<PlayerStatus> {
        let m = self.members.get(&rider)?;
        Some(match m.progress {
            Progress::Joined => PlayerStatus::Joining,
            Progress::Away => PlayerStatus::Away,
            _ if m.role == Role::Spectator => PlayerStatus::Spectating,
            _ if m.run.over() => PlayerStatus::Finished,
            p => p.status(),
        })
    }

    /// Whether a rider's samples go out to the others (`sends`) and the others' come in (`takes`), by its progress and
    /// its part in the round: a spectator watches (its own rider stands at the start, not shown to the others).
    pub fn relay_roles(&self, rider: u16) -> (bool, bool) {
        let Some(m) = self.members.get(&rider) else { return (false, false) };
        let (sends, takes) = match m.progress {
            Progress::Joined | Progress::Away => (false, false),
            Progress::Dressed(_) => (true, false),
            Progress::Loaded(_) | Progress::Ready(_) => (true, true),
        };
        (sends && m.role == Role::Rider, takes)
    }

    pub fn spectates(&self, rider: u16) -> bool {
        self.members.get(&rider).is_some_and(|m| m.role == Role::Spectator)
    }

    /// A rider's control message at the server's tick `now`: its look (first, and again after `LevelLeft`), `Loaded`
    /// (after the look), `Ready` (after `Loaded`), `LevelLeft` (from a launched level: dressed, loaded or ready); in a
    /// round mode the round each names, the start's acknowledgement and the run's reports (`crate::round`). A message
    /// out of its order is refused; one of an older round is dropped. A rider not in the instance is refused as out of
    /// order too (the server places every connection before it reads its messages).
    pub fn control(&mut self, rider: u16, message: &ClientControl, now: u32) -> Result<Accepted, Refused> {
        let name = message.name();
        let Some(m) = self.members.get(&rider) else {
            return Err(Refused::new(Refusal::Order, format!("{name} while not in the instance")));
        };
        let progress = m.progress;
        let order = |p: Progress| Refused::new(Refusal::Order, format!("{name} while {}", p.name()));
        let stale = |round: u16| self.cycle.as_ref().is_some_and(|c| c.older(round));
        let as_rider =
            matches!(message, ClientControl::Ready { .. } | ClientControl::StartAck { .. } | ClientControl::Report(_));
        if m.gave_up && as_rider {
            return Ok(Accepted { stale: true, ..Accepted::default() });
        }
        let mut started = false;
        let mut rerun_start = None;
        let next = match (progress, message) {
            (Progress::Joined | Progress::Away, ClientControl::Appearance(a)) => Progress::Dressed(*a),
            (Progress::Dressed(_) | Progress::Loaded(_) | Progress::Ready(_), ClientControl::LevelLeft) => {
                Progress::Away
            }
            (_, ClientControl::Loaded { round } | ClientControl::Ready { round, .. }) if stale(*round) => {
                return Ok(Accepted { stale: true, ..Accepted::default() });
            }
            (Progress::Dressed(a), ClientControl::Loaded { round }) => {
                self.this_round(*round, name)?;
                Progress::Loaded(a)
            }
            // world (modworld1): a re-run's rider at its start again: its own start after the round's countdown, as
            // the round's start comes its countdown after its riders' `Loaded`
            (Progress::Loaded(a), ClientControl::Loaded { round }) if m.rerun_waits => {
                self.this_round(*round, name)?;
                let countdown = self.cycle.as_ref().map_or(MIN_COUNTDOWN_TICKS, |c| c.rules.countdown);
                rerun_start = Some((*round, now.saturating_add(countdown.max(MIN_COUNTDOWN_TICKS))));
                Progress::Loaded(a)
            }
            (Progress::Loaded(a), ClientControl::Ready { round, .. }) => {
                self.this_round(*round, name)?;
                if m.rerun_waits {
                    return Err(Refused::new(
                        Refusal::EarlyStart,
                        format!("{name} of a re-run whose start is not set (its `Loaded` at its start comes first)"),
                    ));
                }
                let rerun = m.rerun;
                if let Some(c) = self.cycle.as_mut() {
                    c.start_run(rider, m.role, rerun, now)?;
                    started = true;
                }
                Progress::Ready(a)
            }
            (p, ClientControl::StartAck { round }) => {
                let Some(c) = self.cycle.as_mut() else {
                    return Err(Refused::new(Refusal::NoRounds, name));
                };
                return c.start_ack(rider, self.members.get_mut(&rider), p, *round, now);
            }
            (p, ClientControl::Report(report)) => {
                let Some(c) = self.cycle.as_mut() else {
                    return Err(Refused::new(Refusal::NoRounds, name));
                };
                if report.instance != self.id {
                    return Err(Refused::new(
                        Refusal::ReportInstance,
                        format!("instance {} (this rider's: {})", report.instance, self.id),
                    ));
                }
                let at = crate::round::At { mode: self.spec.mode, state: self.state };
                return c.report(rider, self.members.get_mut(&rider), p, report, at);
            }
            (p, _) => return Err(order(p)),
        };
        let left = next == Progress::Away;
        if let Some(m) = self.members.get_mut(&rider) {
            m.progress = next;
            if started {
                m.run.started = Some(now);
            }
            // world (modworld1): a level left ends a freeze (the next level starts unfrozen)
            if left {
                m.frozen = false;
            }
            if let Some((_, tick)) = rerun_start {
                (m.rerun, m.rerun_waits) = (Some(tick), false);
            }
        }
        let mut standings = false;
        if left && let Some(c) = self.cycle.as_mut() {
            standings = c.level_left(rider, self.members.get_mut(&rider), self.state);
        }
        Ok(Accepted { progress: true, standings, rerun_start, ..Accepted::default() })
    }

    /// A round named by `Loaded` / `Ready`: freeride's 0, a round mode's current round (an older one was dropped
    /// before; a later one has not begun).
    fn this_round(&self, round: u16, name: &str) -> Result<(), Refused> {
        let current = self.round();
        if round == current {
            return Ok(());
        }
        let rule = if self.cycle.is_some() { Refusal::FutureRound } else { Refusal::NoRounds };
        Err(Refused::new(rule, format!("{name} of round {round} (this round: {current})")))
    }
}

// world (modworld1)
// props (modprops1)
pub mod props;
mod watch;
mod world;
pub use world::{AnswerRefusal, MAX_UNANSWERED, MAX_UNANSWERED_FORCED, Placed, Unanswered, WorldRefusal};

#[cfg(test)]
mod tests;
