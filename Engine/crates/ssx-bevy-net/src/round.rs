//! A round of a race, trick or survive instance on the client (multiplayer phase 3, `multiplayer.md` §6.1, §6.3): the
//! instance's state and round as the server replicates them; the round's start held at the ride's level start until
//! the step whose time — the server's, as this client estimates it — reaches the start tick, then the game's own GO
//! (A's press edge, `ssx_bevy_world::ride::live::StartGate`); the run's reports from the ride's executions (each with
//! that execution's pose sample); the round's results on the game's results screen from the server's final standings;
//! the next round on the same drop through the game's restart, on another drop through the level left and the drop
//! launched; a player who watches the round (it joined late) follows a remote rider with the gameplay camera.
// Docs/architecture/net-protocol.md §22.4

use bevy::prelude::*;
use ssx_net::lightyear::prelude::LocalTimeline;
use ssx_net::{ClientRoster, ServerClock, ServerSaid, ViewClock};
use ssx_net_proto::{InstanceState, Mode, NetPose, PlayerStatus, PoseFlag, PoseFlags, ProgressReport, ReportKind};

use super::session::NetSession;
use ssx_bevy_shell::shell::game_mode::NetRoundStatus;
use ssx_bevy_shell::shell::live::{LiveLevel, LiveSession};
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::ride::Ride;
use ssx_bevy_world::ride::live::StartGate;
use ssx_ui::game::fe::ava::session::results::ResultsExit;

// the round's wire has the course's splits of the game's score manager
const _: () = assert!(ssx_net_proto::round::SPLITS as usize == ssx_physics::event::SPLITS);

/// What this client follows of its instance's rounds.
#[derive(Resource, Default)]
pub struct Rounds {
    /// The instance's mode when it runs rounds (none: freeride, or not known yet).
    pub mode: Option<Mode>,
    pub state: Option<InstanceState>,
    pub round: Option<u16>,
    /// The round's level (a drop, or a map: round net8).
    pub level: Option<ssx_net_proto::instance::Level>,
    /// This client watches the current round (its player's status).
    pub spectator: bool,
    /// The current round's start tick, once told.
    pub start: Option<u32>,
    /// The step's estimated server time the GO was given on, and the GO's step taken (the ready loop left), this round.
    pub go_given: Option<f64>,
    pub go_taken: Option<f64>,
    /// The ride's step last looked at for reports.
    reported_step: u64,
    /// The current round's reports waiting to go (after its `Ready`, `super::send::control`).
    pub pending: Vec<ProgressReport>,
    /// Reports of executions that recorded no sample, waiting for the next execution's.
    held: Vec<Held>,
    /// The run's result reported this round.
    pub result_sent: bool,
    /// The current round's results are on the screen (the ride's pads held under them).
    pub results_shown: bool,
    /// The rider the spectator's camera follows.
    pub watching: Option<u16>,
    /// This round's steps put on the server's tick grid (`ssx_net::align_steps`) while the ride waits: the grid (the
    /// GO's step is the grid's, `ServerClock::grid_time`).
    aligned: Option<ssx_net::client::StepGrid>,
    /// Reports refused by the wire's own rules (the port's fault), counted.
    pub refused_reports: u64,
    /// The run's execution count on the wire.
    pub executions: Executions,
    /// The sample of the hand-over's execution (the step the ride left its level start on, after the GO), which
    /// `Ready` carries (protocol 7: the validator's start), and the sample two executions later, its second (protocol 8,
    /// at which `Ready` goes: the validator's check of the first executions whatever the samples' parity).
    pub handover: Option<NetPose>,
    pub second: Option<NetPose>,
    /// A freeride player watched: its ride, held at the start, goes by itself once the player rides again.
    watched: bool,
    /// The ride's intro could not be held for this round's start (its last scene ran already): said once.
    unheld_said: bool,
}

/// The run's execution count on the wire (protocol 6, every sample and report; `net-protocol.md` §12): in a round the
/// executions since its GO (the step the GO was given on is 0; before the GO 0), in freeride since the session's first
/// step — the ride's own step count, carried over its restarts (it starts over at each), so that a run's count only
/// grows. The server checks a run's progress on it, never on the samples' time stamps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Executions {
    /// The steps of the ride's earlier lives, the ride's step count when last seen, the GO's step (carried).
    carried: u64,
    last: u64,
    go: Option<u64>,
}

impl Executions {
    /// After a step: the ride's step count (lower than before: a restart started it over, the steps before are
    /// carried).
    pub fn stepped(&mut self, steps: u64) {
        if steps < self.last {
            self.carried = self.carried.saturating_add(self.last);
        }
        self.last = steps;
    }

    /// The GO is given on the ride's next step (its count now `steps`).
    pub fn go(&mut self, steps: u64) {
        self.go = Some(self.carried.saturating_add(steps).saturating_add(1));
    }

    /// The count of the ride's step `step` (of its current life): in a round from the GO, in freeride from the start;
    /// at most the wire's 24 bits.
    pub fn index(&self, step: u64, rounds: bool) -> u32 {
        let at = self.carried.saturating_add(step);
        let since = match (rounds, self.go) {
            (false, _) => at,
            (true, Some(go)) => at.saturating_sub(go),
            (true, None) => 0,
        };
        u32::try_from(since.min(u64::from(ssx_net_proto::MAX_EXECUTION))).unwrap_or(ssx_net_proto::MAX_EXECUTION)
    }

    /// A new round: its GO not given yet (the ride's count carries on).
    fn next_round(self) -> Self {
        Self { go: None, ..self }
    }
}

impl Rounds {
    // world (modworld1)
    /// A server script restarted this rider's run of the round at its start (`respawnRider`): the run's state from
    /// nothing, its start unknown until the server's `StartAt` (sent once this rider said `Loaded` at its start again;
    /// the ride holds at its start until then), the round and the player's part kept; the execution count carries on,
    /// its GO not given yet.
    pub(super) fn rerun(&mut self) {
        *self = Rounds {
            mode: self.mode,
            state: self.state,
            round: self.round,
            level: self.level.clone(),
            spectator: self.spectator,
            watching: self.watching,
            refused_reports: self.refused_reports,
            executions: self.executions.next_round(),
            ..Rounds::default()
        };
    }

    /// A server script moved this player to another instance (`setPlayerInstance`): nothing of the old instance's
    /// rounds stays; the execution count carries on.
    pub(super) fn moved(&mut self) {
        *self = Rounds {
            refused_reports: self.refused_reports,
            executions: self.executions.next_round(),
            ..Rounds::default()
        };
    }

    /// The round's GO may come: a rider of a round whose start is known.
    fn start_known(&self) -> Option<u32> {
        (!self.spectator && self.mode.is_some()).then_some(self.start).flatten()
    }
}

// Discord Rich Presence (round drp1): the presence reads the instance's mode and the round's state
/// Every frame in the shell's `NetRoundSync`: the round tracker's mode and state as the presence reads them (the
/// shell's `NetRoundStatus`, pull request #185: the shell is below this crate).
pub(super) fn sync_status(rounds: Res<Rounds>, mut status: ResMut<NetRoundStatus>) {
    status.set_if_neq(NetRoundStatus { mode: rounds.mode, state: rounds.state });
}

/// The ride waits at its level start for the GO: the intro's ready loop or a round's hold of a way without one
/// (`ssx_physics::nis::RoundHold`, armed by [`gate`]), or the default level start's idle, before the ride's GO since its
/// level start or its restart. The outro's own ready loop after a finish
/// (`toc_layer_intro_snow_start_ready_loop`, about 10 s) and a survive loop's are not the round's start.
pub fn waiting(ride: &Ride) -> bool {
    ride.go_step.is_none()
        && ride.state.start.as_ref().is_some_and(|l| l.intro.as_ref().map_or(l.idle(), |i| i.waits_for_go()))
}

/// Every frame after the session's receive: the instance's round, this player's part in it, the start, the next round's
/// way (the game's restart, or another drop), the results when the server's are final.
pub fn track(
    session: Res<NetSession>,
    mut live: ResMut<LiveSession>,
    (roster, said): (Res<ClientRoster>, Res<ServerSaid>),
    (mut rounds, mut sent): (ResMut<Rounds>, ResMut<super::send::Sent>),
    mut ui: ResMut<GameUiRes>,
    (mut ride, level): (Option<ResMut<Ride>>, Option<ResMut<ssx_bevy_shell::shell::game_level::LevelGame>>),
) {
    if !session.connected() || live.ending() {
        return;
    }
    // the round's results being left for the next round: the post-race menu's choice once it is up; the quit done
    // once the level is gone
    if live.level != LiveLevel::Up {
        ui.session_level_left();
    }
    if let Err(why) = ui.session_results_exit_frame() {
        warn!("network: the session ends: {why}");
        live.end = Some(ssx_bevy_shell::shell::live::LiveEnd { reason: Some(why), refusal: None });
        return;
    }
    let Some(instance) = roster.instance.as_ref() else { return };
    let mode = instance.spec.mode.has_rounds().then_some(instance.spec.mode);
    rounds.mode = mode;
    ui.session_rounds(mode);
    let own = roster.own.and_then(|(r, _)| roster.players.get(&r));
    let spectates = own.is_some_and(|p| p.status == Some(PlayerStatus::Spectating));
    let began = !std::mem::replace(&mut rounds.spectator, spectates) && spectates;
    if mode.is_none() {
        if began && live.level == LiveLevel::Up {
            watching_begun(&mut rounds, &mut sent, &mut ui, ride);
        }
        return;
    }
    let (state, round, on) = (instance.state, instance.round, instance.spec.level.clone());
    if rounds.state != Some(state) {
        info!("network: the round {round}: {} on {on}", state.name());
    }
    let next = rounds.round.is_some_and(|r| r != round);
    let old_level = rounds.level.clone();
    (rounds.state, rounds.round, rounds.level) = (Some(state), Some(round), Some(on.clone()));
    if next {
        next_round(&mut rounds, &mut live, &mut ui, ride, old_level.as_ref(), &on, round);
        return;
    }
    if began && live.level == LiveLevel::Up && !rounds.results_shown {
        watching_begun(&mut rounds, &mut sent, &mut ui, ride);
        return;
    }
    if let Some((r, t)) = said.start
        && r == round
        && rounds.start != Some(t)
    {
        info!("network: the round {round}'s start: tick {t}");
        rounds.start = Some(t);
    }
    // gamemodes (net8): the round over ends this player's run as the server's round limit ended it there — as the
    // run's own time limit would (`EventManager::end_round`): a survive-to-death run loops no more under the results
    // (its loop's level start took the HUD from the results screen and the post-race menu never came)
    if state == InstanceState::Results
        && rounds.go_taken.is_some()
        && let Some(r) = ride.as_mut()
        && r.session.event.round_over.is_none()
    {
        let map = r.map.is_some();
        r.session.event.end_round(map);
        let end = if r.session.event.round_over == Some(true) { "with its value" } else { "failed" };
        info!(
            "network: the round {round} is over: this player's run, if still on, ends as its time limit would ({end})"
        );
    }
    if state == InstanceState::Results
        && !rounds.results_shown
        && live.level == LiveLevel::Up
        && show_results(&mut rounds, &roster, &mut ui, ride)
        && let Some(mut level) = level
    {
        level.session_results_shown(true);
    }
}

/// The player watches from now on: its run is over, and its ride goes back to the start and waits there (one still
/// before its start waits as it is).
fn watching_begun(rounds: &mut Rounds, sent: &mut super::send::Sent, ui: &mut GameUiRes, ride: Option<ResMut<Ride>>) {
    rounds.rerun();
    sent.watching();
    let Some(mut ride) = ride else { return };
    ride.start_gate = StartGate::Hold;
    if ride.state.start.is_none() || ride.go_step.is_some() {
        info!("network: the player watches: its ride goes back to the start");
        ui.fe_call(ssx_ui::game::fe::pause::do_restart);
    }
}

/// The next round: its state from nothing; on the same level the game's restart (from the results screen the
/// post-race menu's way, `RESTART_STAGE`; on the HUD `doRestart`), unless the ride still waits at its start; on another
/// level (a drop or a map, round net8) the level left and the new one launched (`LiveSession::relaunch`).
fn next_round(
    rounds: &mut Rounds,
    live: &mut LiveSession,
    ui: &mut GameUiRes,
    ride: Option<ResMut<Ride>>,
    old_level: Option<&ssx_net_proto::instance::Level>,
    level: &ssx_net_proto::instance::Level,
    round: u16,
) {
    let shown = rounds.results_shown;
    *rounds = Rounds {
        mode: rounds.mode,
        state: rounds.state,
        round: rounds.round,
        level: rounds.level.clone(),
        spectator: rounds.spectator,
        refused_reports: rounds.refused_reports,
        executions: rounds.executions.next_round(),
        ..Rounds::default()
    };
    // another level: this game's disc must have a drop, an event of the round's mode (a map is checked at its launch:
    // the shell's, round net8)
    let other = old_level != Some(level);
    let next = match rounds.mode.filter(|_| other).map(|mode| super::session::session_level(ui, level, mode)) {
        Some(Ok(l)) => Some(l),
        Some(Err(why)) => {
            warn!("network: the session ends: {why}");
            live.end = Some(ssx_bevy_shell::shell::live::LiveEnd { reason: Some(why), refusal: None });
            return;
        }
        None => None,
    };
    if let Some(mut ride) = ride {
        ride.hold_pads(false);
        ride.start_gate = StartGate::Hold;
        if let Some(next) = next {
            info!("network: the round {round} on another level ({level}): the level is left for it");
            live.relaunch = Some(next.clone());
            live.ridden = Some(next);
            // from the results the game's own way: the post-race menu's quit (the shell then launches the drop)
            if shown {
                ui.session_leave_results(ResultsExit::Quit);
            }
            return;
        }
        if live.level != LiveLevel::Up {
            return;
        }
        if shown {
            info!(
                "network: the round {round} on the same level: from the results through the post-race menu's restart"
            );
            ui.session_leave_results(ResultsExit::Restart);
        } else if !waiting(&ride) {
            info!("network: the round {round} on the same level: the game's restart");
            ui.fe_call(ssx_ui::game::fe::pause::do_restart);
        }
    } else if let Some(next) = next {
        live.ridden = Some(next.clone());
        live.relaunch = Some(next);
    }
}

/// The round's final standings on the game's results screen: every rider with its place, value and medal, this
/// player's own goal block; the ride's pads held under the screen (the ride steps on in a session). Whether they were
/// shown (the standings of this round are in).
fn show_results(rounds: &mut Rounds, roster: &ClientRoster, ui: &mut GameUiRes, ride: Option<ResMut<Ride>>) -> bool {
    let Some(round) = rounds.round else { return false };
    let Some((r, rows)) = roster.standings.as_ref() else { return false };
    if *r != round {
        return false;
    }
    let Some(mut ride) = ride else { return false };
    let own = roster.own.map(|(r, _)| r.0);
    let icon = |character: Option<u32>| {
        let fe = ui.fe.as_ref()?;
        fe.career.riders.iter().find(|r| Some(r.key) == character).map(|r| r.icon.clone())
    };
    let results: Vec<ssx_ui::game::fe::ava::session::results::ResultRow> = rows
        .iter()
        .enumerate()
        .map(|(place, row)| {
            let player = roster.players.get(&ssx_net_proto::RiderId(row.rider));
            ssx_ui::game::fe::ava::session::results::ResultRow {
                name: player.map_or_else(|| format!("#{}", row.rider), |p| p.name.clone()),
                icon: icon(player.and_then(|p| p.appearance.map(|a| a.character))).unwrap_or_default(),
                state: row.state,
                invalid: row.invalid,
                clock_ms: row.clock_ms,
                points: row.points,
                descent_mm: row.descent_mm,
                medal: ssx_gameplay::standings::medal(rows, place),
                own: Some(row.rider) == own,
            }
        })
        .collect();
    // the ridden rider's gamertag icon as the results show it (`ride.rs`' `post_event_results_with_splits`)
    let character = ride.character().to_string();
    // results portrait (net6c): the rider's own record by the key the wire names it by (a server resource's rider: its
    // content key; a disc rider: its own), as the leaderboard's rows find it — not its stand-in's (`character`, the
    // name the simulation rides)
    let character_pic = icon(Some(ride.wire_key())).unwrap_or_default();
    let input = ssx_ui::game::fe::ava::session::results::SessionResults {
        event_type: ride.session.event.setup.event_type.map_or(8, |t| t as i32),
        rows: results,
        rewinds: ride.session.event.rewinds,
        character_pic,
        character,
    };
    let place = ui.session_results(&input);
    ui.fe_call(ssx_ui::game::fe::pause::close_for_results);
    ui.fe_call(|fe, env| ssx_ui::game::fe::flow::results_posted(fe, env, false));
    ride.hold_pads(true);
    rounds.results_shown = true;
    info!("network: the round {round}'s results: {} riders, this player's place {place:?}", input.rows.len());
    true
}

/// Every frame after `track` (`PreUpdate`): while the ride waits for a known start, its fixed steps put on the server's
/// tick grid once this round (`ssx_net::align_steps`), a second before the start (`ssx_net::align_due`: the estimate
/// settled over the countdown), so that the GO's step lies at the start tick itself.
pub fn align(
    mut rounds: ResMut<Rounds>,
    ride: Option<Res<Ride>>,
    (mut clock, timeline, mut fixed): (ResMut<ServerClock>, Res<LocalTimeline>, ResMut<Time<Fixed>>),
) {
    let Some(start) = rounds.start_known() else { return };
    if rounds.aligned.is_some() || !ride.is_some_and(|r| waiting(&r)) {
        return;
    }
    if !ssx_net::client::align_due(&clock, &timeline, &fixed, start) {
        return;
    }
    if let Some((shift, grid)) = ssx_net::client::align_steps(&mut clock, &timeline, &mut fixed) {
        info!("network: the round {:?}'s steps on the server's tick grid: moved {shift:.3} ticks", rounds.round);
        rounds.aligned = Some(grid);
    }
}

/// The server's time of the step about to run (or just run) as this client estimates it: lightyear's tick of the fixed
/// step (`FixedFirst` counted it) less the client's lead.
fn step_time(clock: &ServerClock, timeline: &LocalTimeline) -> Option<f64> {
    clock.server_time(f64::from(timeline.tick().0))
}

// props (modprops1)
impl Rounds {
    /// The server's time of the step about to run as this client takes it: on the grid fixed at the round's alignment
    /// (the GO's step at the start tick), else lightyear's estimate.
    pub fn step_clock(&self, clock: &ServerClock, timeline: &LocalTimeline) -> Option<f64> {
        match self.aligned {
            Some(grid) => Some(clock.grid_time(timeline.tick().0, grid)),
            None => step_time(clock, timeline),
        }
    }
}

/// Before every step (`FixedUpdate`, before the ride's): the ride's start gate — held at the level start until the
/// step nearest the round's start (its server time within half a tick of the start tick, or later: the steps are on
/// the tick grid, `align`), then the GO (`StartGate::Go`, which the ride turns free once the GO is taken); free in
/// freeride and once the ride has left its start.
pub fn gate(
    mut rounds: ResMut<Rounds>,
    live: Res<LiveSession>,
    ride: Option<ResMut<Ride>>,
    (clock, timeline): (Res<ServerClock>, Res<LocalTimeline>),
) {
    let Some(mut ride) = ride else { return };
    if !live.rules.is_some_and(|r| r.rounds) {
        freeride_gate(&mut rounds, &mut ride);
        return;
    }
    if ride.state.start.is_none() {
        ride.start_gate = StartGate::Free;
        return;
    }
    // a way without a ready loop is held at its last scene's entry until the round's GO (`ssx_physics::nis::RoundHold`;
    // armed before the ride's first step: the direct way's last scene from the level start)
    if rounds.go_given.is_none()
        && let Some(i) = ride.state.start.as_mut().and_then(|l| l.intro.as_mut())
        && !i.hold_for_round()
        && !std::mem::replace(&mut rounds.unheld_said, true)
    {
        warn!("network: the intro's last scene runs already, it cannot wait for the round's start");
    }
    if rounds.go_given.is_some() {
        // the GO given this round: the ride presses until its ready loop ends (then free; the jump plays; a held way's
        // GO is its release, `ssx_bevy_world::ride::step`)
        if ride.go_step.is_some() && rounds.go_taken.is_none() {
            rounds.go_taken = step_time(&clock, &timeline);
        }
        return;
    }
    // on the grid fixed at the alignment the step at the start tick; unaligned (the start came while the ride did not
    // wait) the step nearest it by the estimate
    let now = rounds.step_clock(&clock, &timeline);
    match (rounds.start_known(), now) {
        (Some(t), Some(now)) if now + 0.5 >= f64::from(t) && waiting(&ride) => {
            info!(
                "network: the round {:?}'s start: the GO given at step {} (the server's time {now:.3}, {:+.3} ticks from \
                 the start tick {t})",
                rounds.round,
                ride.steps + 1,
                now - f64::from(t)
            );
            rounds.go_given = Some(now);
            rounds.executions.go(ride.steps);
            ride.start_gate = StartGate::Go { pressed: false };
        }
        _ => ride.start_gate = StartGate::Hold,
    }
}

/// Freeride's start gate: free, but held at the start while the player watches; the ride then goes by itself as soon as
/// it can.
fn freeride_gate(rounds: &mut Rounds, ride: &mut Ride) {
    if ride.state.start.is_none() || ride.go_step.is_some() || !(rounds.spectator || rounds.watched) {
        rounds.watched &= rounds.spectator;
        ride.start_gate = StartGate::Free;
        return;
    }
    if rounds.spectator {
        rounds.watched = true;
        if let Some(i) = ride.state.start.as_mut().and_then(|l| l.intro.as_mut()) {
            let _ = i.hold_for_round();
        }
        ride.start_gate = StartGate::Hold;
    } else if waiting(ride) && !matches!(ride.start_gate, StartGate::Go { .. }) {
        ride.start_gate = StartGate::Go { pressed: false };
    }
}

/// The step the ride left its level start on (the intro's hand-over, after the GO): its sample for `Ready`. A step that
/// recorded no block (none is known at the hand-over) leaves it to the next step's, which the server finds.
fn handover(rounds: &mut Rounds, ride: &Ride, (time, view): (f64, f64), rounds_mode: bool) {
    match step_sample(rounds, ride, (time, view), rounds_mode, "the hand-over's") {
        Some(p) => {
            info!(
                "network: the hand-over at step {} (execution {}, the server's time {time:.2})",
                ride.steps,
                p.execution()
            );
            rounds.handover = Some(p);
        }
        None => warn!("network: no sample of the hand-over's step {}: `Ready` takes the next one", ride.steps),
    }
}

/// The step two executions after the hand-over's: its sample, `Ready`'s second (protocol 8). A step that recorded no
/// block leaves it to the next step's, whose execution the server finds (it takes two after the hand-over's alone).
fn second(rounds: &mut Rounds, ride: &Ride, (time, view): (f64, f64), rounds_mode: bool) {
    let Some(due) = rounds.handover.as_ref().and_then(|h| h.execution().checked_add(2)) else { return };
    if rounds.executions.index(ride.steps, rounds_mode) < due {
        return;
    }
    match step_sample(rounds, ride, (time, view), rounds_mode, "the second") {
        Some(p) => {
            if p.execution() != due {
                warn!("network: `Ready`'s second sample at execution {}, not {due}", p.execution());
            }
            rounds.second = Some(p);
        }
        None => warn!("network: no sample of step {} for `Ready`'s second: the next one's", ride.steps),
    }
}

/// The sample of the ride's current step (its pose block, its execution's count, its server time and view time), or
/// none when the step recorded no block or the wire refuses it (`what`: the sample's name in the warning).
fn step_sample(
    rounds: &Rounds,
    ride: &Ride,
    (time, view): (f64, f64),
    rounds_mode: bool,
    what: &str,
) -> Option<NetPose> {
    let blocks = ride.pose_blocks.as_ref()?;
    let (step, block) = blocks.newest.as_ref().filter(|(step, _)| *step == ride.steps)?;
    let flags = PoseFlags::default().with_warp_epoch(blocks.epoch);
    let execution = rounds.executions.index(*step, rounds_mode);
    NetPose::at(time, flags, block.clone())
        .and_then(|p| p.with_execution(execution)?.with_view_time(view))
        .inspect_err(|e| warn!("network: {what} sample of step {step} is refused by the wire's rules: {e}"))
        .ok()
}

/// After every step (`FixedUpdate`, after the ride's): the run's execution count, and its reports of this execution — a
/// split reached, a trick round's points at a combo's end, the result (a finish, or the event's end without one) —
/// each with this execution's pose sample stamped with its server time and its execution's count; kept until the
/// round's `Ready` is sent.
pub fn reports(
    mut rounds: ResMut<Rounds>,
    live: Res<LiveSession>,
    ride: Option<Res<Ride>>,
    (clock, view, timeline): (Res<ServerClock>, Res<ViewClock>, Res<LocalTimeline>),
    roster: Res<ClientRoster>,
) {
    let Some(ride) = ride else { return };
    rounds.executions.stepped(ride.steps);
    // the hand-over's sample for `Ready`: a round's after its GO, freeride's at its level start's end
    let rounds_mode = live.rules.is_some_and(|r| r.rounds);
    if ride.state.start.is_some() {
        (rounds.handover, rounds.second) = (None, None);
    } else if (rounds.handover.is_none() || rounds.second.is_none())
        && (!rounds_mode || rounds.go_given.is_some())
        && let Some(time) = step_time(&clock, &timeline)
        && let Some(view) = view.of(time)
    {
        if rounds.handover.is_none() {
            handover(&mut rounds, &ride, (time, view), rounds_mode);
        } else {
            second(&mut rounds, &ride, (time, view), rounds_mode);
        }
    }
    let (Some(mode), Some(round)) = (rounds.mode, rounds.round) else { return };
    if rounds.spectator || !live.rules.is_some_and(|r| r.rounds) || rounds.go_given.is_none() || rounds.result_sent {
        return;
    }
    if ride.steps == rounds.reported_step {
        return;
    }
    rounds.reported_step = ride.steps;
    let (Some(e), Some(time), Some(instance)) =
        (ride.last_exec.as_ref(), step_time(&clock, &timeline), roster.own.map(|(_, i)| i))
    else {
        return;
    };
    let Some(view_time) = view.of(time) else { return };
    let x = &ride.session.event;
    let s = &ride.state;
    let points = s.score.score.max(0.0).min(ssx_net_proto::round::MAX_POINTS as f32) as u32;
    let descent_mm = x.descent_mm(s.score.descent);
    let rewinds = u16::try_from(x.rewinds).unwrap_or(u16::MAX);
    let loops = u16::try_from(x.loops).unwrap_or(u16::MAX);
    let held =
        |kind, split, clock_ms, points, descent_mm| Held { kind, split, clock_ms, points, descent_mm, rewinds, loops };
    if let Some((k, ms)) = e.event.split
        && let Ok(k) = u8::try_from(k)
    {
        rounds.held.push(held(ReportKind::Split, Some(k), ms, points, descent_mm));
    }
    if mode == Mode::Trick && s.score.combo_ended.is_some() {
        rounds.held.push(held(ReportKind::Points, None, x.clock.ms(), points, descent_mm));
    }
    // the result's own record: its clock, points and descent (`build_result`)
    if e.event.results
        && let Some(r) = x.result.as_ref()
    {
        let kind = if r.failed { ReportKind::Failed } else { ReportKind::Finish };
        rounds.held.push(held(kind, None, r.time_ms, r.points, r.descent_mm));
        rounds.result_sent = true;
    }
    if rounds.held.is_empty() {
        return;
    }
    // the sample of this execution (`LiveBlocks` recorded it after the step); an execution without one (a respawn's:
    // its block is the next execution's) hands its reports to the next execution's sample
    let Some(blocks) = ride.pose_blocks.as_ref() else { return };
    let Some((step, block)) = blocks.newest.as_ref().filter(|(step, _)| *step == ride.steps) else {
        info!("network: no pose block of step {}: {} reports go with the next one's", ride.steps, rounds.held.len());
        return;
    };
    let mut flags = PoseFlags::default().with_warp_epoch(blocks.epoch);
    if blocks.rewinding {
        flags = flags.with(PoseFlag::Rewind);
    }
    let execution = rounds.executions.index(*step, true);
    let Ok(sample) =
        NetPose::at(time, flags, block.clone()).and_then(|p| p.with_execution(execution)?.with_view_time(view_time))
    else {
        rounds.refused_reports += 1;
        rounds.held.clear();
        return;
    };
    for h in std::mem::take(&mut rounds.held) {
        let report = ProgressReport {
            instance,
            round,
            kind: h.kind,
            split: h.split,
            clock_ms: h.clock_ms.min(ssx_net_proto::round::MAX_CLOCK_MS),
            points: h.points.min(ssx_net_proto::round::MAX_POINTS),
            descent_mm: h.descent_mm,
            rewinds: h.rewinds,
            loops: h.loops,
            sample: sample.clone(),
        };
        match ProgressReport::new(report) {
            Ok(r) => {
                info!(
                    "network: report of step {step}: {} {:?} at {} ms (execution {execution}, the server's time \
                     {time:.2})",
                    h.kind.name(),
                    h.split,
                    r.clock_ms
                );
                rounds.pending.push(r);
            }
            Err(e) => {
                rounds.refused_reports += 1;
                error!("network: a report the wire refuses (the port's fault): {e}");
            }
        }
    }
}

/// A report of an execution waiting for its sample: what happened and the event's values there.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    kind: ReportKind,
    split: Option<u8>,
    clock_ms: u32,
    points: u32,
    descent_mm: u32,
    rewinds: u16,
    loops: u16,
}

/// The time the drawn views are seen at (the server's, as this client estimates it now).
pub fn view_time(clock: &ServerClock, timeline: &LocalTimeline, fixed: &Time<Fixed>) -> Option<f64> {
    clock.server_now(timeline, fixed)
}

#[cfg(test)]
mod tests {
    use super::Executions;

    #[test]
    fn the_execution_count_starts_at_the_go_and_carries_over_restarts() {
        let mut e = Executions::default();
        for steps in 1..=40 {
            e.stepped(steps);
        }
        // a round's samples before its GO: 0; freeride's from the first step
        assert_eq!((e.index(40, true), e.index(40, false)), (0, 40));
        // the GO given before step 41: that step is 0
        e.go(40);
        e.stepped(41);
        assert_eq!(e.index(41, true), 0);
        for steps in 42..=100 {
            e.stepped(steps);
        }
        assert_eq!(e.index(100, true), 59);
        // a restart: the ride's count starts over, the run's goes on
        e.stepped(1);
        assert_eq!(e.index(1, true), 60);
        e.stepped(2);
        assert_eq!(e.index(2, true), 61);
        // the next round: none until its GO, then from it
        let mut e = e.next_round();
        e.stepped(3);
        assert_eq!(e.index(3, true), 0);
        e.go(3);
        e.stepped(4);
        e.stepped(5);
        assert_eq!(e.index(5, true), 1);
        // the wire's 24 bits at the most
        let mut e = Executions::default();
        e.stepped(u64::MAX / 2);
        assert_eq!(e.index(u64::MAX / 2, false), ssx_net_proto::MAX_EXECUTION);
    }
}
