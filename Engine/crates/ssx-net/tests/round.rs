//! A race round over loopback UDP (phase 3, `harness::round`): the cycle from the lobby to the next round's drop, the
//! start told to every rider, the standings the server orders by the riders' own clocks and replicates; and every
//! hostile round message the contract names, each kicked with its rule while the honest rider rides on.

use core::time::Duration;

use ssx_gameplay::instance::Refusal;
use ssx_gameplay::round::CycleRules;
use ssx_net::harness::round::{self, ROTATION};
use ssx_net::server::{KickReason, ServerStats};
use ssx_net_proto::{ClientControl, InstanceState, Mode, ReportKind, StandingState};

/// A short cycle: two riders form a round at once, three seconds of countdown (the least), a minute's limit.
const RULES: CycleRules =
    CycleRules { min_players: 2, lobby_wait: 0, load_timeout: 300, countdown: 90, round_limit: 1_800, results: 60 };

/// The harness's frame.
const FRAME: Duration = Duration::from_micros(16_667);

/// The ticks from the GO to the start of an honest rider's clock (the jump; the clock starts at the hand-over).
const JUMP: f64 = 45.0;

/// Every rider dressed and at the start (`Loaded`), the start received by all; the round and its tick.
fn to_the_start(peers: &mut ssx_net::harness::Peers, riders: &[usize]) -> (u16, u32) {
    for &c in riders {
        round::send(peers, c, [ClientControl::Appearance(round::look()), ClientControl::Loaded { round: 0 }]);
    }
    let told = |p: &mut ssx_net::harness::Peers| riders.iter().all(|&c| round::start(p, c).is_some());
    assert!(peers.steps_for(Duration::from_secs(20), told), "every rider is told the start");
    let start = round::start(peers, riders[0]).expect("the start");
    assert!(riders.iter().all(|&c| round::start(peers, c) == Some(start)), "one start for all");
    start
}

/// Runs until client `c`'s estimate of the server's time reaches `t`.
fn until_time(peers: &mut ssx_net::harness::Peers, c: usize, t: f64) {
    let reached = |p: &mut ssx_net::harness::Peers| round::server_time(p, c).is_some_and(|now| now >= t);
    assert!(peers.steps_for(Duration::from_secs(30), reached), "client {c} reaches tick {t}");
}

#[test]
fn a_race_round_orders_the_riders_by_their_own_clocks_and_rotates() {
    let mut peers = round::riders(3, Mode::Race, RULES, None).expect("three riders");
    let (r, t) = to_the_start(&mut peers, &[0, 1, 2]);
    assert_eq!(r, 0);
    for c in 0..3 {
        round::send(&mut peers, c, [ClientControl::StartAck { round: r }]);
    }
    // the GO at the start, the jump, then `Ready`
    until_time(&mut peers, 0, f64::from(t) + JUMP);
    assert_eq!(round::instance(&peers, 0).map(|i| i.0), Some(InstanceState::Running));
    for c in 0..3 {
        round::send(&mut peers, c, [ssx_net::harness::ready(r)]);
    }
    // the splits, then the finishes: the clocks put rider 2 first, then 0, then 1, whatever the order they arrive in
    for k in 0..9u8 {
        until_time(&mut peers, 0, f64::from(t) + JUMP + 15.0 * f64::from(k + 1));
        for c in 0..3 {
            let clock = round::clock(&peers, c, t, 1_600 + 100 * c as u32);
            let rep = round::report(&peers, c, r, ReportKind::Split, Some(k), clock);
            round::send(&mut peers, c, [ClientControl::Report(Box::new(rep))]);
        }
    }
    until_time(&mut peers, 0, f64::from(t) + JUMP + 150.0);
    for (c, behind) in [(1, 1_500), (0, 1_700), (2, 1_900)] {
        let clock = round::clock(&peers, c, t, behind);
        let rep = round::report(&peers, c, r, ReportKind::Finish, None, clock);
        round::send(&mut peers, c, [ClientControl::Report(Box::new(rep))]);
    }
    let results = |p: &mut ssx_net::harness::Peers| {
        (0..3).all(|c| round::instance(p, c).is_some_and(|i| i.0 == InstanceState::Results))
    };
    assert!(peers.steps_for(Duration::from_secs(5), results), "every finish in: the results");
    peers.run_until(Duration::from_millis(500), |_| false);
    let riders: Vec<u16> = (0..3).map(|c| round::rider(&peers, c).expect("a rider number")).collect();
    for c in 0..3 {
        let (round, rows) = round::standings(&peers, c).expect("the standings");
        assert_eq!(round, r);
        let order: Vec<u16> = rows.iter().map(|row| row.rider).collect();
        assert_eq!(order, [riders[2], riders[0], riders[1]], "client {c}: the riders' own clocks decide");
        assert!(rows.iter().all(|row| row.state == StandingState::Finished));
    }
    // the results' time, then the rotation's next drop in round 1
    let next = |p: &mut ssx_net::harness::Peers| {
        (0..3).all(|c| round::instance(p, c).is_some_and(|i| i.1 == 1 && i.2 == ROTATION[1]))
    };
    assert!(peers.steps_for(Duration::from_secs(10), next), "round 1 on the rotation's next drop");
    // the lobby forms the round at once (no wait, three present); every level must come up again: none has, so it loads
    let loading = |p: &mut ssx_net::harness::Peers| {
        round::instance(p, 0).is_some_and(|i| (i.0, i.1) == (InstanceState::Loading, 1))
    };
    assert!(peers.steps_for(Duration::from_secs(5), loading), "round 1 loads its drop");
    peers.run_until(Duration::from_millis(300), |_| false);
    assert!(round::standings(&peers, 0).is_some_and(|(round, rows)| round == 1 && rows.is_empty()));
    let stats = peers.server.world().resource::<ServerStats>();
    assert_eq!((stats.kicked, stats.starts_sent), (0, 3), "{stats:?}");
}

/// The contract's hostile round messages, one per client in one round, each kicked with its rule; the honest rider
/// beside them finishes and keeps its row, the kicked riders' rows stay — as left, but for the finish rider 6 had in
/// before its second (a result the round took stays: whether a kicked rider's result counts is the validator's).
#[test]
fn hostile_round_messages_are_kicked_with_their_rule() {
    let mut peers = round::riders(8, Mode::Race, RULES, None).expect("eight riders");
    let (r, t) = to_the_start(&mut peers, &(0..8).collect::<Vec<_>>());
    // 0: the GO before the start (its `Ready` in the countdown); 1: a finish before the start
    round::send(&mut peers, 0, [ssx_net::harness::ready(r)]);
    let early = round::report(&peers, 1, r, ReportKind::Finish, None, 0);
    round::send(&mut peers, 1, [ClientControl::Report(Box::new(early))]);
    until_time(&mut peers, 2, f64::from(t) + JUMP);
    for c in 2..8 {
        round::send(&mut peers, c, [ssx_net::harness::ready(r)]);
    }
    until_time(&mut peers, 2, f64::from(t) + JUMP + 60.0);
    // 2: a clock beyond the ticks since the start; 3: splits out of order; 4: another instance; 5: a round not begun;
    // 6: a second finish; 7: honest
    let beyond = round::clock(&peers, 2, t, 0) + 5_000;
    let rep = |p: &ssx_net::harness::Peers, c: usize, kind, split| {
        let clock = round::clock(p, c, t, 1_600);
        round::report(p, c, r, kind, split, clock)
    };
    let mut clock_beyond = rep(&peers, 2, ReportKind::Split, Some(0));
    clock_beyond.clock_ms = beyond;
    round::send(&mut peers, 2, [ClientControl::Report(Box::new(clock_beyond))]);
    let (s3, s1) = (rep(&peers, 3, ReportKind::Split, Some(3)), rep(&peers, 3, ReportKind::Split, Some(1)));
    round::send(&mut peers, 3, [ClientControl::Report(Box::new(s3)), ClientControl::Report(Box::new(s1))]);
    let mut other = rep(&peers, 4, ReportKind::Split, Some(0));
    other.instance = 99;
    round::send(&mut peers, 4, [ClientControl::Report(Box::new(other))]);
    let mut future = rep(&peers, 5, ReportKind::Split, Some(0));
    future.round = r + 1;
    round::send(&mut peers, 5, [ClientControl::Report(Box::new(future))]);
    let (f1, f2) = (rep(&peers, 6, ReportKind::Finish, None), rep(&peers, 6, ReportKind::Finish, None));
    round::send(&mut peers, 6, [ClientControl::Report(Box::new(f1)), ClientControl::Report(Box::new(f2))]);
    let honest = rep(&peers, 7, ReportKind::Split, Some(0));
    round::send(&mut peers, 7, [ClientControl::Report(Box::new(honest))]);
    // a newcomer while the round runs watches: its level up, its report refused
    let late = peers.add_client(99).expect("a newcomer");
    let placed =
        |p: &mut ssx_net::harness::Peers| p.connected(late) && p.synced(late) && round::rider(p, late).is_some();
    assert!(peers.steps_for(Duration::from_secs(10), placed), "the newcomer is placed");
    round::send(&mut peers, late, [ClientControl::Appearance(round::look()), ClientControl::Loaded { round: r }]);
    peers.run_until(Duration::from_millis(500), |_| false);
    let watching = round::report(&peers, late, r, ReportKind::Split, Some(0), 1_000);
    round::send(&mut peers, late, [ClientControl::Report(Box::new(watching))]);
    let all = |p: &mut ssx_net::harness::Peers| p.server.world().resource::<ServerStats>().kicked >= 8;
    assert!(peers.steps_for(Duration::from_secs(5), all), "eight kicks");
    peers.run_until(Duration::from_millis(500), |_| false);
    let stats = peers.server.world().resource::<ServerStats>().clone();
    let mut kicks: Vec<KickReason> = stats.kick_reasons.iter().copied().collect();
    kicks.sort_by_key(|k| format!("{k:?}"));
    let mut want = vec![
        KickReason::Round(Refusal::EarlyStart),
        KickReason::Round(Refusal::ReportEarly),
        KickReason::Round(Refusal::ReportClock),
        KickReason::Round(Refusal::ReportOrder),
        KickReason::Round(Refusal::ReportInstance),
        KickReason::Round(Refusal::FutureRound),
        KickReason::Round(Refusal::ReportOrder),
        KickReason::Round(Refusal::Spectator),
    ];
    want.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(kicks, want, "{:?}", stats.refusals);
    for (_, detail) in &stats.refusals {
        println!("refused: {detail}");
    }
    assert!(peers.connected(7), "the honest rider rides on");
    let finish = rep(&peers, 7, ReportKind::Finish, None);
    round::send(&mut peers, 7, [ClientControl::Report(Box::new(finish))]);
    let over = |p: &mut ssx_net::harness::Peers| round::instance(p, 7).is_some_and(|i| i.0 == InstanceState::Results);
    assert!(peers.steps_for(Duration::from_secs(5), over), "the round ends: every other rider left");
    peers.run_until(Duration::from_millis(300), |_| false);
    let (_, rows) = round::standings(&peers, 7).expect("the standings");
    assert_eq!(rows.len(), 8, "every rider of the round has a row");
    let six =
        rows.iter().find(|row| row.state == StandingState::Finished && row.rider != round::rider(&peers, 7).unwrap());
    assert!(six.is_some(), "rider 6's first finish stays: {rows:?}");
    assert_eq!(rows[1].rider, round::rider(&peers, 7).expect("rider"), "the honest rider's later clock: second");
    assert_eq!(rows[1].state, StandingState::Finished);
    assert!(rows[2..].iter().all(|row| row.state == StandingState::Left), "{rows:?}");
}

/// Reports forged ahead of the server's time (round netkick1): their executions claim 20 ticks (0.67 s) and 60 ticks
/// (2 s) more than the ticks since the start, beyond any run's horizon (the server-measured one-way bound, the jitter
/// and unaligned-GO margins, the ticks the server lost, the clock rates' tolerance: a few ticks on loopback). Each is
/// refused `ReportFuture`, while an honest rider that stood 1.2 s across the GO (no update, nothing sent; its process
/// descheduled) sends its `Ready` and its reports late, never ahead, and finishes.
#[test]
fn reports_forged_ahead_are_refused_while_a_stalled_honest_rider_finishes() {
    let mut peers = round::riders(3, Mode::Race, RULES, None).expect("three riders");
    let (r, t) = to_the_start(&mut peers, &[0, 1, 2]);
    for c in 0..3 {
        round::send(&mut peers, c, [ClientControl::StartAck { round: r }]);
    }
    // rider 0 stands from 35 ticks before the start to 1.2 s later
    until_time(&mut peers, 1, f64::from(t) - 35.0);
    for _ in 0..72 {
        peers.step_without(&[0]);
    }
    until_time(&mut peers, 1, f64::from(t) + JUMP);
    for c in 0..3 {
        round::send(&mut peers, c, [ssx_net::harness::ready(r)]);
    }
    until_time(&mut peers, 1, f64::from(t) + JUMP + 30.0);
    let rep = |p: &ssx_net::harness::Peers, c: usize, kind, split| {
        let clock = round::clock(p, c, t, 1_600);
        round::report(p, c, r, kind, split, clock)
    };
    for (c, more) in [(1usize, 20u32), (2, 60)] {
        let mut forged = rep(&peers, c, ReportKind::Split, Some(0));
        let claimed = forged.sample.execution() + more;
        forged.sample = forged.sample.clone().with_execution(claimed).expect("an execution the wire takes");
        round::send(&mut peers, c, [ClientControl::Report(Box::new(forged))]);
    }
    let honest = rep(&peers, 0, ReportKind::Split, Some(0));
    round::send(&mut peers, 0, [ClientControl::Report(Box::new(honest))]);
    let two = |p: &mut ssx_net::harness::Peers| p.server.world().resource::<ServerStats>().kicked >= 2;
    assert!(peers.steps_for(Duration::from_secs(5), two), "two kicks");
    peers.run_until(Duration::from_millis(300), |_| false);
    let stats = peers.server.world().resource::<ServerStats>().clone();
    assert_eq!(
        stats.kick_reasons.iter().copied().collect::<Vec<_>>(),
        vec![KickReason::Round(Refusal::ReportFuture); 2],
        "{:?}",
        stats.refusals
    );
    for (_, detail) in &stats.refusals {
        println!("refused: {detail}");
        assert!(detail.contains("beyond the run's horizon"), "{detail}");
    }
    assert!(peers.connected(0) && !peers.connected(1) && !peers.connected(2), "only the forgers are ended");
    until_time(&mut peers, 0, f64::from(t) + JUMP + 150.0);
    let finish = rep(&peers, 0, ReportKind::Finish, None);
    round::send(&mut peers, 0, [ClientControl::Report(Box::new(finish))]);
    let over = |p: &mut ssx_net::harness::Peers| round::instance(p, 0).is_some_and(|i| i.0 == InstanceState::Results);
    assert!(peers.steps_for(Duration::from_secs(5), over), "the stalled honest rider finishes: the results");
    peers.run_until(Duration::from_millis(300), |_| false);
    let (_, rows) = round::standings(&peers, 0).expect("the standings");
    let own = round::rider(&peers, 0).expect("a rider number");
    assert_eq!((rows[0].rider, rows[0].state), (own, StandingState::Finished), "{rows:?}");
    assert_eq!(peers.server.world().resource::<ServerStats>().kicked, 2);
}

/// Reports the wire itself refuses — a split beyond the course's nine, a split byte on a finish, a clock beyond the
/// event clock's cap, an unknown kind — end the connection as a malformed control message, whatever the round's state;
/// the other riders stay.
#[test]
fn reports_the_wire_refuses_end_the_connection() {
    let mut peers = round::riders(5, Mode::Race, RULES, None).expect("five riders");
    for c in 0..5 {
        round::send(&mut peers, c, [ClientControl::Appearance(round::look()), ClientControl::Loaded { round: 0 }]);
    }
    peers.run_until(Duration::from_millis(500), |_| false);
    let encoded = |p: &ssx_net::harness::Peers, c: usize, kind, split| {
        ClientControl::Report(Box::new(round::report(p, c, 0, kind, split, 1_000))).encode()
    };
    // the report's bytes after the control message's kind and length: kind at 4, split at 5, the clock at 6…9
    let at = |field: usize| 3 + field;
    let mut split_nine = encoded(&peers, 0, ReportKind::Split, Some(8));
    split_nine[at(5)] = 9;
    let mut finish_split = encoded(&peers, 1, ReportKind::Finish, None);
    finish_split[at(5)] = 2;
    let mut clock = encoded(&peers, 2, ReportKind::Split, Some(0));
    clock[at(6)..at(10)].copy_from_slice(&3_600_000u32.to_be_bytes());
    let mut kind = encoded(&peers, 3, ReportKind::Split, Some(0));
    kind[at(4)] = 7;
    for (c, bytes) in [split_nine, finish_split, clock, kind].into_iter().enumerate() {
        round::send_raw(&mut peers, c, bytes).expect("sent");
    }
    let four = |p: &mut ssx_net::harness::Peers| p.server.world().resource::<ServerStats>().kicked >= 4;
    assert!(peers.steps_for(Duration::from_secs(5), four), "four kicks");
    peers.run_until(Duration::from_millis(300), |_| false);
    let stats = peers.server.world().resource::<ServerStats>().clone();
    assert_eq!(stats.kick_reasons.iter().copied().collect::<Vec<_>>(), vec![KickReason::MalformedControl; 4]);
    assert!(peers.connected(4), "the fifth rider stays");
}

#[test]
fn a_rider_who_asks_to_watch_is_a_spectator_and_an_event_the_server_does_not_know_is_no_offence() {
    use ssx_net::client::ScriptSend;
    use ssx_net::server::ScriptInbox;
    use ssx_net_proto::PlayerStatus;
    use ssx_net_proto::scripts::{ScriptBody, ScriptItem};
    let mut peers = round::riders(3, Mode::Race, RULES, None).expect("three riders");
    let (r, t) = to_the_start(&mut peers, &[0, 1, 2]);
    until_time(&mut peers, 0, f64::from(t) + JUMP);
    for c in 0..3 {
        round::send(&mut peers, c, [ssx_net::harness::ready(r)]);
    }
    let push = |peers: &mut ssx_net::harness::Peers, item: &ScriptItem| {
        let mut out = peers.clients[0].world_mut().resource_mut::<ScriptSend>();
        out.push(item).expect("room");
    };
    let own = round::rider(&peers, 0).expect("a rider number");
    let status = |p: &mut ssx_net::harness::Peers, c: usize| {
        let roster = p.clients[c].world().resource::<ssx_net::ClientRoster>();
        roster.players.get(&ssx_net_proto::RiderId(own)).and_then(|p| p.status)
    };
    push(&mut peers, &ssx_net_proto::watch::request(true));
    let watching = |p: &mut ssx_net::harness::Peers| (0..3).all(|c| status(p, c) == Some(PlayerStatus::Spectating));
    assert!(peers.steps_for(Duration::from_secs(5), watching), "every game is told");
    // what the rider had sent before it knew, and a wish to ride in the round it left
    let late = round::report(&peers, 0, r, ReportKind::Split, Some(0), 1_000);
    round::send(&mut peers, 0, [ClientControl::Report(Box::new(late))]);
    push(&mut peers, &ssx_net_proto::watch::request(false));
    // an older server's sight of the request: an event without a package, handed on to its script host
    let body = ScriptBody::Event { name: "avalanche:unknown".into(), source: 1, args: vec![1] };
    push(&mut peers, &ScriptItem { package: None, body });
    peers.run_until(Duration::from_millis(700), |_| false);
    assert_eq!(status(&mut peers, 0), Some(PlayerStatus::Spectating), "a round under way takes nobody in");
    assert_eq!(peers.server.world().resource::<ScriptInbox>().0.len(), 1, "the choice itself is no script's");
    assert_eq!(peers.server.world().resource::<ServerStats>().kicked, 0);
}

#[test]
fn the_riders_levels_go_to_the_games_that_told_theirs_and_choices_that_come_too_fast_end_as_the_last() {
    use ssx_net::client::{RiderLevels, ScriptReceived, ScriptSend};
    use ssx_net_proto::PlayerStatus;
    use ssx_net_proto::watch::{own_level, request};
    use std::collections::BTreeMap;
    let mut peers = round::riders(3, Mode::Race, RULES, None).expect("three riders");
    let ids: Vec<u16> = (0..3).map(|c| round::rider(&peers, c).expect("a rider number")).collect();
    let push = |peers: &mut ssx_net::harness::Peers, c: usize, item| {
        peers.clients[c].world_mut().resource_mut::<ScriptSend>().push(&item).expect("room");
    };
    let levels = |p: &ssx_net::harness::Peers, c: usize| p.clients[c].world().resource::<RiderLevels>().0.clone();
    // the third game is an older one: it tells nothing and is told nothing
    push(&mut peers, 0, own_level(Some(15)));
    push(&mut peers, 1, own_level(None));
    let both = BTreeMap::from([(ids[0], 15)]);
    let told = |p: &mut ssx_net::harness::Peers| levels(p, 0) == both && levels(p, 1) == both;
    assert!(peers.steps_for(Duration::from_secs(5), told));
    push(&mut peers, 1, own_level(Some(2)));
    let both = BTreeMap::from([(ids[0], 15), (ids[1], 2)]);
    let told = |p: &mut ssx_net::harness::Peers| levels(p, 0) == both && levels(p, 1) == both;
    assert!(peers.steps_for(Duration::from_secs(5), told));
    let old = peers.clients[2].world();
    assert!(old.resource::<RiderLevels>().0.is_empty() && old.resource::<ScriptReceived>().wires == 0);
    // (the others are not at the start yet: the lobby waits, and the rider may go either way)
    round::send(&mut peers, 0, [ClientControl::Appearance(round::look()), ClientControl::Loaded { round: 0 }]);
    let status = |p: &ssx_net::harness::Peers| {
        let roster = p.clients[1].world().resource::<ssx_net::ClientRoster>();
        roster.players.get(&ssx_net_proto::RiderId(ids[0])).and_then(|p| p.status)
    };
    let dressed = |p: &mut ssx_net::harness::Peers| status(p).is_some_and(|s| s != PlayerStatus::Joining);
    assert!(peers.steps_for(Duration::from_secs(5), dressed));
    assert_ne!(status(&peers), Some(PlayerStatus::Spectating));
    // forty choices, each the other of the one before, a frame apart; the last of them to watch
    let watches = |p: &ssx_net::harness::Peers| status(p) == Some(PlayerStatus::Spectating);
    let (mut now, mut changes) = (false, 0);
    for k in 0..40 {
        push(&mut peers, 0, request(k % 2 == 1));
        peers.step();
        changes += u32::from(std::mem::replace(&mut now, watches(&peers)) != now);
    }
    let watching = |p: &mut ssx_net::harness::Peers| watches(p);
    assert!(peers.steps_for(Duration::from_secs(5), watching));
    // (four at once and one a second)
    let most = 4 + (40.0 * FRAME.as_secs_f64()).ceil() as u32;
    assert!((1..=most).contains(&changes), "{changes} of at most {most}");
    peers.run_until(Duration::from_secs(2), |_| false);
    assert!(watching(&mut peers));
    assert_eq!(peers.server.world().resource::<ServerStats>().kicked, 0);
}
