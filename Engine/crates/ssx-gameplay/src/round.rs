//! A round mode's cycle (`multiplayer.md` §6.1, §6.3): lobby → loading → countdown → running → results → the
//! rotation's next drop and the next round's lobby; the riders of a round, their start and their runs' reports, the
//! standings. Every time is the server's network tick (30 a second, one simulation step).
//!
//! - **Lobby**: players gather on the round's drop (their levels load, the GO is held). With at least `min_players`
//!   present (not away) for `lobby_wait`, or the instance full, the round forms.
//! - **Loading**: the players present wait until every one's level is up for this round (`Loaded`), at most
//!   `load_timeout`. Those whose level is up are the round's riders; the others watch. Fewer than `min_players`: back
//!   to the lobby.
//! - **Countdown**: the start `T` = now + `countdown` (at least 3 s), told to each rider (`StartAt`); each
//!   acknowledges.
//! - **Running** from `T`: a rider's `Ready` (its GO taken at `T`, the jump done) starts its run; its reports follow.
//!   The round ends when every rider's run is over (finished, failed, left) or `round_limit` after `T`: the server's
//!   time limit, which ends the runs still riding as the level's own time limit would (round net8: with their
//!   result where the level's rules say so, [`Instance::set_results_at_limit`]; else without one).
//! - **Results** for `results`, then the next drop of the rotation, the next round's lobby: every rider's level must be
//!   up again (its progress back to dressed, its look kept).
// Docs/architecture/net-protocol.md §22

use std::collections::BTreeMap;

use ssx_net_proto::instance::Level;
use ssx_net_proto::{Check, InstanceState, Mode, ProgressReport, ReportKind, StandingRow, StandingState, TICK_HZ};

use crate::instance::{Accepted, Instance, Member, Progress, Refusal, Refused};

/// The fewest ticks from the countdown's start to the round's start: the plan's "at least 3 s ahead" (`StartAt` must
/// reach every rider before its tick under a 100 ms round trip with loss: the reliable channel's resends).
pub const MIN_COUNTDOWN_TICKS: u32 = 3 * TICK_HZ;

/// How far a report's clock may exceed its execution's index (the executions since the rider's GO, protocol 6): none.
/// The event clock counts the executions from the race start, 22 executions after the GO at the quickest, and the
/// dilations only slow it: a clock beyond the executions themselves is no run's (one between them and the quickest race
/// start is the validation's `clock` check under the server's policy). The report's time stamp is not used: it is the
/// client's estimate of the server's time, which a stall of either side moves (`net-protocol.md` §27.6).
pub const REPORT_CLOCK_SLACK_TICKS: f64 = 0.0;

/// The cycle's times and counts (`server.toml`'s `[game]`; each a port choice there, the game has no multiplayer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CycleRules {
    /// Players present before a round forms (1 …).
    pub min_players: u16,
    pub lobby_wait: u32,
    pub load_timeout: u32,
    /// At least [`MIN_COUNTDOWN_TICKS`].
    pub countdown: u32,
    pub round_limit: u32,
    pub results: u32,
}

/// A player's part in the current round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// It rides the round (or will: it was present when the round formed).
    #[default]
    Rider,
    /// It joined after the round's riders were set, or its level was not up at the countdown: it watches.
    Spectator,
}

/// A rider's run in the current round, as its reports told it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    /// The server's tick its `Ready` came (its run started).
    pub started: Option<u32>,
    /// The server's tick its start's acknowledgement came.
    pub acked: Option<u32>,
    pub split: Option<u8>,
    /// The standing's clock: a race's at its last split or its finish (a failed race keeps its last split's), the
    /// other modes' at the newest report.
    pub clock_ms: u32,
    /// The newest report's clock (the event clock never goes back).
    pub latest_ms: u32,
    pub points: u32,
    pub descent_mm: u32,
    pub rewinds: u16,
    pub loops: u16,
    /// The server's time of its newest report's execution by the run's count: the start tick and the executions since
    /// the GO (ticks; 0 before one). Not the sample's time stamp, which is the client's estimate.
    pub time: f64,
    pub state: Option<StandingState>,
    pub reports: u32,
    /// The check the server's validation invalidated the run for (its state then [`StandingState::Invalidated`]).
    pub invalid: Option<Check>,
}

impl Run {
    /// The run is over: its finish, its end without a result, its rider gone from it, its result invalidated.
    pub fn over(&self) -> bool {
        matches!(
            self.state,
            Some(StandingState::Finished | StandingState::Failed | StandingState::Left | StandingState::Invalidated)
        )
    }
}

/// The cycle's own state besides the instance's.
#[derive(Clone, Debug)]
pub struct Cycle {
    pub rules: CycleRules,
    /// The rotation's levels (drops; maps since round net8).
    pub rotation: Vec<Level>,
    /// The rotation's index of the current level.
    pub at: usize,
    pub round: u16,
    /// The tick the instance's state was entered.
    pub since: u32,
    /// The lobby's count reached `min_players` at this tick.
    pub gathered: Option<u32>,
    /// The round's start tick (from the countdown's start).
    pub start: Option<u32>,
    /// The riders who left the round's run (the standings keep them).
    pub gone: BTreeMap<u16, Run>,
    /// The standings, in their order, and whether they changed since the last take.
    pub rows: Vec<StandingRow>,
    pub rows_changed: bool,
    /// The server validates the rounds: a drop's round forms only once its rules are loaded (`rules_ready`; set
    /// again false with every drop of the rotation).
    pub rules_required: bool,
    pub rules_ready: bool,
    /// Changes made between two ticks (a skipped drop), handed out with the next tick's.
    pub carry: Changes,
    // operation (net4b)
    /// The server stops (`Instance::stop`): the tick by which a round under way ends; no round forms after it.
    pub stop: Option<u32>,
    // gamemodes (net8)
    /// The current level's runs end with their result at a time limit (`ssx_rules::gamemode::TimeUp::Result`: a
    /// survive-to-death event's, or a gamemode's that says so): the round's limit ends the runs still riding with
    /// their newest report's value. Set with the level's rules ([`Instance::set_results_at_limit`]); false until then
    /// and for a level without them (the round's limit then ends a run without a result).
    pub results_at_limit: bool,
    // world (modworld1)
    /// A script's `startCountdown` (the server's tick it came): at the next tick a lobby forms the round with whoever is
    /// present, its wait and fewest players aside (the loading then waits for their levels as a round's does: all up,
    /// or its load timeout); a loading starts the round with the riders whose level is up, its wait aside.
    pub forced: Option<u32>,
    /// The round in its loading was formed by a script: one rider whose level is up is enough.
    pub formed: bool,
}

/// Where a report is judged: the instance's mode and state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct At {
    pub mode: Mode,
    pub state: InstanceState,
}

/// What a cycle's update changed (the server replicates it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The state, the round or the drop changed.
    pub state: bool,
    /// The countdown began: the round, its start tick and its riders.
    pub start: Option<(u16, u32, Vec<u16>)>,
    // world (modworld1)
    /// The scene changed (a new level's start took the scripts' back): every client is sent the new one.
    pub scene: bool,
    // props (modprops1)
    /// The props a new level took away (their handles): every client is sent the instance's props again.
    pub props: Vec<u64>,
    /// Players' parts changed (their statuses).
    pub roles: bool,
    pub standings: bool,
}

impl Cycle {
    pub(crate) fn new(rules: CycleRules, rotation: Vec<Level>, now: u32) -> Self {
        Self {
            rules,
            rotation,
            at: 0,
            round: 0,
            since: now,
            gathered: None,
            start: None,
            gone: BTreeMap::new(),
            rows: Vec::new(),
            rows_changed: true,
            results_at_limit: false,
            rules_required: false,
            rules_ready: true,
            carry: Changes::default(),
            // operation (net4b)
            stop: None,
            // world (modworld1)
            forced: None,
            formed: false,
        }
    }

    /// A round before the current one (by the wrapping distance: rounds count on past 65 535).
    pub fn older(&self, round: u16) -> bool {
        (1..0x8000).contains(&self.round.wrapping_sub(round))
    }

    /// A rider's `Ready` of this round: its GO taken (only a rider's, only once the round has started — a re-run's
    /// once its own start has come, world modworld1).
    pub(crate) fn start_run(&mut self, rider: u16, role: Role, rerun: Option<u32>, now: u32) -> Result<(), Refused> {
        if role == Role::Spectator {
            return Err(Refused::new(Refusal::Spectator, format!("rider {rider} watches this round")));
        }
        match rerun.or(self.start) {
            Some(t) if now >= t => Ok(()),
            Some(t) => Err(Refused::new(Refusal::EarlyStart, format!("at tick {now}, the start is {t}"))),
            None => Err(Refused::new(Refusal::EarlyStart, format!("at tick {now}, before the countdown"))),
        }
    }
}

impl Member {
    /// The player's part in a round that has not begun.
    fn role_ahead(&self) -> Role {
        if self.watches { Role::Spectator } else { Role::Rider }
    }
}

impl Instance {
    /// The cycle's update at the server's tick `now` (every tick): the state's transitions and what changed.
    pub fn tick(&mut self, now: u32) -> Changes {
        let Some(mut c) = self.cycle.take() else { return Changes::default() };
        let mut out = std::mem::take(&mut c.carry);
        let present = self.members.values().filter(|m| m.progress != Progress::Away && !m.watches).count();
        let elapsed = now.saturating_sub(c.since);
        // operation (net4b): the server's stop governs this tick (`round/stop.rs`)
        let stopping = self.stop_step(&mut c, now, &mut out);
        match self.state {
            _ if stopping => {}
            InstanceState::Lobby => {
                let enough = present >= usize::from(c.rules.min_players);
                if !enough {
                    c.gathered = None;
                } else if c.gathered.is_none() {
                    c.gathered = Some(now);
                }
                let waited = c.gathered.is_some_and(|g| now.saturating_sub(g) >= c.rules.lobby_wait);
                // world (modworld1): a script's `startCountdown` forms the round with whoever is present; the loading
                // waits for their levels as a round's does
                let forced = c.forced.is_some() && present > 0;
                if ((enough && (waited || present >= self.capacity)) || forced) && c.rules_ready {
                    if forced {
                        (c.forced, c.formed) = (None, true);
                    }
                    self.enter(&mut c, InstanceState::Loading, now, &mut out);
                } else if present == 0 {
                    c.forced = None;
                }
            }
            InstanceState::Loading => {
                let loaded = |m: &Member| matches!(m.progress, Progress::Loaded(_));
                let all = self.members.values().filter(|m| m.progress != Progress::Away && !m.watches).all(loaded);
                // world (modworld1): a script's `startCountdown` in the loading starts with the riders whose level is
                // up now; a round a script formed needs one of them
                let forced = c.forced.take().is_some();
                let fewest = if forced || c.formed { 1 } else { c.rules.min_players.max(1) };
                if all || elapsed >= c.rules.load_timeout || forced {
                    c.formed = false;
                    // the round's riders: the players whose level is up; the others watch it
                    let mut riders = Vec::new();
                    for (&r, m) in &mut self.members {
                        m.run = Run::default();
                        // world (modworld1): every run of the round from its start
                        (m.rerun, m.rerun_waits) = (None, false);
                        m.role = if loaded(m) && !m.watches { Role::Rider } else { Role::Spectator };
                        if m.role == Role::Rider {
                            m.gave_up = false;
                            riders.push(r);
                        }
                    }
                    out.roles = true;
                    if riders.len() < usize::from(fewest) {
                        // too few: the lobby again, everyone the next round's rider
                        for m in self.members.values_mut() {
                            m.role = m.role_ahead();
                        }
                        c.gathered = None;
                        self.enter(&mut c, InstanceState::Lobby, now, &mut out);
                    } else {
                        let t = now.saturating_add(c.rules.countdown.max(MIN_COUNTDOWN_TICKS));
                        c.start = Some(t);
                        c.gone.clear();
                        for &r in &riders {
                            if let Some(m) = self.members.get_mut(&r) {
                                m.run.state = Some(StandingState::Racing);
                            }
                        }
                        out.start = Some((c.round, t, riders));
                        self.enter(&mut c, InstanceState::Countdown, now, &mut out);
                        c.rows_changed = true;
                    }
                }
            }
            InstanceState::Countdown => {
                if c.start.is_some_and(|t| now >= t) {
                    self.enter(&mut c, InstanceState::Running, now, &mut out);
                }
            }
            InstanceState::Running => {
                let racing =
                    self.members.values().any(|m| m.role == Role::Rider && m.run.state.is_some() && !m.run.over());
                let limit = c.start.is_some_and(|t| now.saturating_sub(t) >= c.rules.round_limit);
                if limit && racing {
                    self.end_at_limit(&c);
                }
                if !racing || limit {
                    self.enter(&mut c, InstanceState::Results, now, &mut out);
                    c.rows_changed = true;
                }
            }
            InstanceState::Results => {
                if elapsed >= c.rules.results {
                    self.next_drop(&mut c, now, &mut out);
                }
            }
        }
        if std::mem::take(&mut c.rows_changed) {
            let rows = self.standings_rows(&c);
            if rows != c.rows {
                c.rows = rows;
                out.standings = true;
            }
        }
        self.cycle = Some(c);
        out
    }

    /// The rotation's next drop and the next round: every level must be up again (its rules too, when the server
    /// validates).
    fn next_drop(&mut self, c: &mut Cycle, now: u32, out: &mut Changes) {
        c.at = (c.at + 1) % c.rotation.len().max(1);
        if let Some(level) = c.rotation.get(c.at) {
            self.spec.level.clone_from(level);
        }
        c.round = c.round.wrapping_add(1);
        (c.start, c.gathered) = (None, None);
        // world (modworld1)
        (c.forced, c.formed) = (None, false);
        c.gone.clear();
        c.rules_ready = !c.rules_required;
        c.results_at_limit = false;
        for m in self.members.values_mut() {
            m.role = m.role_ahead();
            m.gave_up &= m.watches;
            m.run = Run::default();
            if let Progress::Loaded(a) | Progress::Ready(a) = m.progress {
                m.progress = Progress::Dressed(a);
            }
            // world (modworld1): the next level starts unfrozen, every run from the round's start
            (m.frozen, m.rerun, m.rerun_waits) = (false, None, false);
        }
        // world (modworld1): the next level's scene is its own
        out.scene |= self.scene.reset();
        // props (modprops1): and none of the scripts' props
        out.props.extend(self.props.reset());
        out.roles = true;
        c.rows_changed = true;
        self.enter(c, InstanceState::Lobby, now, out);
    }

    // gamemodes (net8)
    /// A running round ended by a limit — its own `round_limit`, or the server's stop (`stop.rs`) — as the level's
    /// time-up: a run still riding ends with its result where the level's rules post one at their limit
    /// ([`Cycle::results_at_limit`]: a survive-to-death run, its descent and loops), else it stays unplaced.
    fn end_at_limit(&mut self, c: &Cycle) {
        if !c.results_at_limit {
            return;
        }
        for m in self.members.values_mut() {
            if m.role == Role::Rider && m.run.state == Some(StandingState::Racing) {
                m.run.state = Some(StandingState::Finished);
            }
        }
    }

    fn enter(&mut self, c: &mut Cycle, state: InstanceState, now: u32, out: &mut Changes) {
        self.state = state;
        c.since = now;
        out.state = true;
    }

    /// The standings of the current round in their order (none before its riders are set).
    fn standings_rows(&self, c: &Cycle) -> Vec<StandingRow> {
        let last = self.state == InstanceState::Results;
        let row = |rider: u16, run: &Run| {
            let tick = run.time.max(0.0).floor().min(f64::from(u32::MAX));
            StandingRow {
                rider,
                state: run.state.unwrap_or(StandingState::Racing),
                split: run.split,
                clock_ms: run.clock_ms,
                points: run.points,
                descent_mm: run.descent_mm,
                tick: tick as u32,
                fraction: ((run.time - tick).clamp(0.0, 1.0) * 255.0) as u8,
                invalid: run.invalid,
            }
        };
        let mut rows: Vec<StandingRow> = self
            .members
            .iter()
            .filter(|(_, m)| m.role == Role::Rider && m.run.state.is_some())
            .map(|(&r, m)| row(r, &m.run))
            .chain(c.gone.iter().map(|(&r, run)| row(r, run)))
            .collect();
        crate::standings::order(self.spec.mode, &mut rows, last);
        rows
    }

    /// The standings of the current round in their order.
    pub fn standings(&self) -> &[StandingRow] {
        self.cycle.as_ref().map_or(&[], |c| &c.rows)
    }

    /// The server validates this instance's rounds: each drop's round forms only once [`Self::set_rules_ready`] says
    /// its rules are loaded.
    pub fn require_rules(&mut self) {
        if let Some(c) = self.cycle.as_mut() {
            (c.rules_required, c.rules_ready) = (true, false);
        }
    }

    /// The current drop's rules are loaded (or not).
    pub fn set_rules_ready(&mut self, ready: bool) {
        if let Some(c) = self.cycle.as_mut() {
            c.rules_ready = ready;
        }
    }

    pub fn rules_ready(&self) -> bool {
        self.cycle.as_ref().is_none_or(|c| c.rules_ready)
    }

    // gamemodes (net8)
    /// The current level's rules end a run at its time limit with its result (or not): the round's limit ends the runs
    /// still riding so ([`Cycle::results_at_limit`]).
    pub fn set_results_at_limit(&mut self, results: bool) {
        if let Some(c) = self.cycle.as_mut() {
            c.results_at_limit = results;
        }
    }

    /// The current drop's rules did not load: in the lobby, the rotation's next drop and round (its changes go out
    /// with the next tick's); whether it moved on.
    pub fn skip_drop(&mut self, now: u32) -> bool {
        if self.state != InstanceState::Lobby {
            return false;
        }
        let Some(mut c) = self.cycle.take() else { return false };
        let mut out = std::mem::take(&mut c.carry);
        self.next_drop(&mut c, now, &mut out);
        c.carry = out;
        self.cycle = Some(c);
        true
    }

    /// The rotation's levels (freeride: none).
    pub fn rotation(&self) -> &[Level] {
        self.cycle.as_ref().map_or(&[], |c| &c.rotation)
    }

    /// The server's validation invalidated `rider`'s run of the current round for `check` (the first check stands; a
    /// rider who left keeps its row): its row leaves the ranking with the reason. Whether the row changed.
    pub fn invalidate(&mut self, rider: u16, check: Check) -> bool {
        let Some(c) = self.cycle.as_mut() else { return false };
        let run = match self.members.get_mut(&rider) {
            Some(m) if m.role == Role::Rider && m.run.state.is_some() => &mut m.run,
            _ => match c.gone.get_mut(&rider) {
                Some(run) => run,
                None => return false,
            },
        };
        if run.invalid.is_some() {
            return false;
        }
        (run.invalid, run.state) = (Some(check), Some(StandingState::Invalidated));
        c.rows_changed = true;
        true
    }

    /// The standings again after a change outside the tick (an invalidation): whether they changed.
    pub fn refresh_standings(&mut self) -> bool {
        let Some(mut c) = self.cycle.take() else { return false };
        let mut changed = false;
        if std::mem::take(&mut c.rows_changed) {
            let rows = self.standings_rows(&c);
            if rows != c.rows {
                c.rows = rows;
                changed = true;
            }
        }
        self.cycle = Some(c);
        changed
    }
}

impl Cycle {
    /// A rider's level left during the round (`LevelLeft`): its run is over (left). Whether the standings changed.
    pub(crate) fn level_left(&mut self, _rider: u16, m: Option<&mut Member>, state: InstanceState) -> bool {
        let Some(m) = m else { return false };
        let in_round = matches!(state, InstanceState::Countdown | InstanceState::Running);
        if in_round && m.role == Role::Rider && m.run.state.is_some() && !m.run.over() {
            m.run.state = Some(StandingState::Left);
            self.rows_changed = true;
            return true;
        }
        false
    }

    /// A rider's connection ended: a rider of the round keeps its row (left).
    pub(crate) fn left(&mut self, rider: u16, m: &Member) {
        if m.role == Role::Rider && m.run.state.is_some() {
            let mut run = m.run;
            if !run.over() {
                run.state = Some(StandingState::Left);
            }
            self.gone.insert(rider, run);
            self.rows_changed = true;
        }
    }

    /// A rider's acknowledgement of its round's start (once, a rider's, while the countdown or the round runs).
    pub(crate) fn start_ack(
        &mut self,
        rider: u16,
        m: Option<&mut Member>,
        progress: Progress,
        round: u16,
        now: u32,
    ) -> Result<Accepted, Refused> {
        if self.older(round) {
            return Ok(Accepted { stale: true, ..Accepted::default() });
        }
        if round != self.round {
            return Err(Refused::new(Refusal::FutureRound, format!("a start's acknowledgement of round {round}")));
        }
        let Some(m) = m else { return Err(Refused::new(Refusal::Order, "not in the instance")) };
        if m.role == Role::Spectator {
            return Err(Refused::new(Refusal::Spectator, format!("rider {rider} watches this round")));
        }
        if self.start.is_none()
            || m.run.acked.is_some()
            || !matches!(progress, Progress::Loaded(_) | Progress::Ready(_))
        {
            return Err(Refused::new(Refusal::Order, format!("a start's acknowledgement while {}", progress.name())));
        }
        m.run.acked = Some(now);
        Ok(Accepted::default())
    }

    /// A report of a rider's run: of this instance (checked by the caller) and round, a rider's whose run started, in
    /// the run's order, its clock within its execution count (the executions since its GO). A report of an older round,
    /// or of this round once its results are in, is dropped. Its execution against the server's own time is the
    /// server's hold (`ssx_net::server`) and the validation's.
    pub(crate) fn report(
        &mut self,
        rider: u16,
        m: Option<&mut Member>,
        progress: Progress,
        r: &ProgressReport,
        at: At,
    ) -> Result<Accepted, Refused> {
        let At { mode, state } = at;
        let kind = r.kind.name();
        if self.older(r.round) || (r.round == self.round && state == InstanceState::Results) {
            return Ok(Accepted { stale: true, ..Accepted::default() });
        }
        if r.round != self.round {
            return Err(Refused::new(Refusal::FutureRound, format!("a {kind} of round {}", r.round)));
        }
        let Some(m) = m else { return Err(Refused::new(Refusal::Order, "not in the instance")) };
        if m.role == Role::Spectator {
            return Err(Refused::new(Refusal::Spectator, format!("a {kind} of rider {rider}, who watches")));
        }
        // world (modworld1): a re-run's start is its own
        let (Some(t), Some(_), Progress::Ready(_)) = (m.rerun.or(self.start), m.run.started, progress) else {
            return Err(Refused::new(Refusal::ReportEarly, format!("a {kind} before the rider's start")));
        };
        if state != InstanceState::Running {
            return Err(Refused::new(Refusal::ReportOrder, format!("a {kind} while the instance is {}", state.name())));
        }
        // the report's execution (the GO's 0); how far it may lie ahead of the server's own time is the server's hold
        // (`ssx_net::server::instance`: a report ahead waits, one beyond the horizon is refused `ReportFuture`)
        let executions = f64::from(r.sample.execution());
        let allowed_ms = (executions + REPORT_CLOCK_SLACK_TICKS) * 1000.0 / f64::from(TICK_HZ);
        if f64::from(r.clock_ms) > allowed_ms {
            return Err(Refused::new(
                Refusal::ReportClock,
                format!("a {kind} with the clock {} ms at execution {executions:.0} (the start {t})", r.clock_ms),
            ));
        }
        let time = f64::from(t) + executions;
        let run = &mut m.run;
        // a run the validation invalidated rides on: its reports are taken and dropped (they rank nothing)
        if run.invalid.is_some() {
            return Ok(Accepted { dropped: true, ..Accepted::default() });
        }
        let order = |why: &str| Err(Refused::new(Refusal::ReportOrder, format!("a {kind}: {why}")));
        if run.over() {
            return order("after the run's end");
        }
        // the event clock never goes back within a loop (a rewind's clock runs on; a survive-to-death loop starts it
        // again: the loop restart 0x824C9F78 clears it), nor does the run's execution count (it carries over the ride's
        // restarts; two reports of one execution share it)
        if run.reports > 0 && r.loops == run.loops && r.clock_ms < run.latest_ms {
            return order("its clock before the last report's");
        }
        if run.reports > 0 && time < run.time {
            return order("its execution before the last report's");
        }
        // a survive-to-death run's splits start over with every loop (the loop restart 0x824C9F78): a loop's splits
        // after the last loop's
        if r.loops < run.loops {
            return order("its loops fewer than the last report's");
        }
        match r.kind {
            ReportKind::Split => {
                let next_loop = r.loops > run.loops;
                if !next_loop && r.split.is_some_and(|k| run.split.is_some_and(|last| k <= last)) {
                    return order("a split not after the last");
                }
                run.split = r.split;
            }
            ReportKind::Points if mode != Mode::Trick => return order("points outside a trick round"),
            ReportKind::Points => {}
            ReportKind::Finish => run.state = Some(StandingState::Finished),
            ReportKind::Failed => run.state = Some(StandingState::Failed),
        }
        // a race's failed run stays at its furthest split and the clock there (the measure of a race without a finish)
        if !(mode == Mode::Race && r.kind == ReportKind::Failed) {
            run.clock_ms = r.clock_ms;
        }
        (run.latest_ms, run.points, run.descent_mm) = (r.clock_ms, r.points, r.descent_mm);
        (run.rewinds, run.loops, run.time) = (r.rewinds, r.loops, time);
        run.reports += 1;
        self.rows_changed = true;
        Ok(Accepted { progress: run.over(), standings: true, ..Accepted::default() })
    }
}

// operation (net4b)
mod stop;
pub use stop::StopPlan;
// scripts (net7)
mod script;

#[cfg(test)]
mod tests;
