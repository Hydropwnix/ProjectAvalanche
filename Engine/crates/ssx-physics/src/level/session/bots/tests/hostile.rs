//! Hostile replays and catch-up curves in a race beside a grinding player (rnhostile10, findings 1 and 2; no game
//! files: a flat world, a wipeout flow of one node). The loaders refuse such replays
//! (`ssx_formats::ghost::check_ghost_values`); the race itself must not panic on what reaches it, nor any reader of
//! the session its racer at such a place or on such a clock.

use std::sync::Arc;

use glam::Vec3;
use ssx_assets::ghosts::{GhostPose, GhostReplay, Track};

use super::super::wipeout::{WipeoutFlow, WipeoutNode};
use super::super::*;
use crate::rider::RiderState;
use crate::testutil::{plane, world};

/// A pose at `p`, facing +z.
fn pose(p: [f32; 3]) -> GhostPose {
    GhostPose {
        trajectory_rotation: [0.0, 0.0, 0.0, 1.0],
        trajectory_position: p,
        rotations: [[0.0, 0.0, 0.0, 1.0]; 29],
        translations: [[0.0; 3]; 12],
        flags: 0,
        classic_rig: false,
        velocity: [0.0; 3],
        snow_spray_carving: [0.0; 3],
        snow_spray_speed: 0.0,
        landing_impact: 0.0,
        snow_coverage: 0.0,
        snow_coverage_code: 0,
        depth_below_snow: 0.0,
        velocity_code: 0,
        ground_normal: [0.0; 3],
    }
}

/// 30 samples 1/3 s apart, 3 m beside `at` and 0.1 m further along z each (rnhostile10's race), `edit` applied to the
/// `GMPY` times and poses.
pub(super) fn replay(at: Vec3, edit: impl FnOnce(&mut [f32], &mut [GhostPose])) -> GhostReplay {
    let times: Vec<f32> = (0..30u8).map(|k| f32::from(k) / 3.0).collect();
    let points: Vec<[f32; 3]> = (0..30u8).map(|k| (at + Vec3::new(3.0, 0.0, 0.1 * f32::from(k))).to_array()).collect();
    let (mut gmpy_times, mut poses) = (times.clone(), points.iter().map(|&p| pose(p)).collect::<Vec<_>>());
    edit(&mut gmpy_times, &mut poses);
    let header = ssx_formats::ghost::UserHeader { gamertag: "Hostile".into(), gear_flags: 0, score: 1, build: 0 };
    GhostReplay {
        id: 9,
        header,
        posi: Track { times: times.clone(), samples: points },
        gmpy: Track { times: gmpy_times, samples: poses },
        scor: Track { times, samples: vec![0.0; 30] },
    }
}

/// `sf_ghost_wipeout` reduced to its idle node: no entry, branch or tag.
pub(super) fn flow() -> Arc<WipeoutFlow> {
    let idle = WipeoutNode {
        name: "idle".into(),
        entry: Vec::new(),
        entry_not: Vec::new(),
        transitions: Vec::new(),
        windows: Vec::new(),
        tags: Vec::new(),
        branch_out: None,
    };
    Arc::new(WipeoutFlow { nodes: vec![idle], start: 0 })
}

/// The player standing on a flat world, grinding.
fn grinding_player() -> RiderState {
    let w = world(plane(500.0, 0.0));
    let mut s = RiderState::spawn(&w, Vec3::new(0.0, 50.0, 0.0), Vec3::Z).expect("ground");
    s.grind.carving.is_grinding = true;
    s
}

/// A race of `replay`'s racer (a friend's ghost) beside `s`, run for `updates` feeds of 1/30 s as the session runs it,
/// `before` called ahead of each step; racer 0's (position, avoiding the grinding player, clock) per feed.
fn run(
    s: &mut RiderState,
    replay: GhostReplay,
    course: Option<crate::event::Course>,
    updates: usize,
    mut before: impl FnMut(usize, &mut BotRace),
) -> Vec<(Vec3, bool, f32)> {
    let mut race = BotRace { wipeout: Some(flow()), course, ..BotRace::default() };
    race.add_friend_ghost(friend_ghost_request(9, "Hostile".into()), replay).expect("a race without idles");
    race.on_race_start();
    race.update_racers(FADE_STEP_S, &[]);
    let mut out = Vec::new();
    for k in 0..updates {
        before(k, &mut race);
        race.step(s, k == 0, 1.0 / 60.0, 1.0 / 30.0, 1.0);
        race.update_racers(FADE_STEP_S, &[]);
        let b = &race.bots[0];
        let scale = b.wipeout.as_ref().map_or(1.0, |w| w.time_scale);
        assert!(scale.is_finite(), "update {k}: the time scale {scale}");
        out.push((b.position, b.player_is_grinding, b.clock.seconds));
    }
    out
}

/// A `GMPY` block whose trajectory is NaN, beside the grinding player: the racer avoids the player, its position turns
/// NaN as the ring reads the block, and the time scale's select steps the whole difference (the clamp panicked).
#[test]
fn a_nan_trajectory_beside_a_grinding_player_does_not_panic() {
    let mut s = grinding_player();
    let at = s.traj;
    let r = replay(at, |_, poses| poses[6].trajectory_position = [f32::NAN; 3]);
    let out = run(&mut s, r, None, 120, |_, _| {});
    let nan = out.iter().position(|(p, ..)| p.is_nan()).expect("the NaN reaches the position");
    assert!(out[nan - 1].1, "the racer avoided the grinding player before");
}

/// A `GMPY` time of +∞ (every `POSI` time finite), beside the grinding player: the ring's span is ∞, its refined
/// reciprocal NaN, the position NaN; no panic.
#[test]
fn an_infinite_gmpy_time_beside_a_grinding_player_does_not_panic() {
    let mut s = grinding_player();
    let at = s.traj;
    let r = replay(at, |times, _| times[6] = f32::INFINITY);
    let out = run(&mut s, r, None, 120, |_, _| {});
    let nan = out.iter().position(|(p, ..)| !p.is_finite()).expect("the non-finite read reaches the position");
    assert!(out[nan - 1].1, "the racer avoided the grinding player before");
}

/// rnhostile10's curve (xs −30, −20, 20, 30; ys −MAX, −MAX, MAX, MAX: a NaN factor at a lead of 0 far from the end)
/// is no curve, so the racer it was handed at update 20 keeps a factor of 1 and a finite clock.
#[test]
fn a_curve_that_could_overflow_never_reaches_the_clock() {
    let mut b = vec![0u8; 0x54];
    b[0x10..0x14].copy_from_slice(&4u32.to_be_bytes());
    let (xs, ys) = ([-30.0f32, -20.0, 20.0, 30.0], [-f32::MAX, -f32::MAX, f32::MAX, f32::MAX]);
    for k in 0..4 {
        b[0x14 + 4 * k..0x18 + 4 * k].copy_from_slice(&xs[k].to_be_bytes());
        b[0x34 + 4 * k..0x38 + 4 * k].copy_from_slice(&ys[k].to_be_bytes());
    }
    let curve = CatchUpCurve::from_raw(&b);
    let mut s = grinding_player();
    let at = s.traj;
    let course = Some(crate::event::Course { start_y: at.y + 10.0, end_y: at.y - 5000.0 });
    let out = run(&mut s, replay(at, |_, _| {}), course, 40, |k, race| {
        if k == 20 {
            race.bots[0].curve = curve.clone();
        }
    });
    assert!(out.iter().all(|(p, _, clock)| p.is_finite() && clock.is_finite()), "{out:?}");
    assert_eq!(curve, None);
}

/// A replay's samples are held to the session's sample bound: the ghost check's coordinate bound is the pose rules'
/// (the two crates do not depend on each other; this crate sees both).
#[test]
fn a_replays_coordinate_bound_is_the_sessions() {
    assert_eq!(ssx_content::package::MAX_GHOST_COORDINATE, ssx_gameplay::pose_rules::MAX_COORDINATE_M);
}

/// A curve of one value: ys `y` at xs −50 and 100 (the disc's curves' span; rnghostfix1's probe: ys at ±f32::MAX/3, the
/// largest a curve may hold, `vault_records::MAX_CATCHUP_Y`).
fn level_curve(y: f32) -> CatchUpCurve {
    CatchUpCurve::new(vec![(-50.0, y), (100.0, y)]).expect("a curve within the bounds")
}

/// What a session's racer meets, case by case: its replay's `GMPY` trajectory from sample 6 on (`place`), its curve
/// from update 20 on (`curve`), its clock set at update 20 (`clock`).
struct Hostile {
    name: &'static str,
    place: Option<[f32; 3]>,
    curve: Option<f32>,
    clock: Option<f32>,
}

/// The hostile places and clocks a racer can reach (the replays the loaders refuse, and what a curve at its bounds
/// still makes of a clean replay: rnghostfix1's probe, a clock of ±1.1e38 and places of NaN, ±∞ and ±1.1e36 m).
fn hostile_cases() -> Vec<Hostile> {
    let place = |name, p| Hostile { name, place: Some(p), curve: None, clock: None };
    let clock = |name, c| Hostile { name, place: None, curve: None, clock: Some(c) };
    let third = f32::MAX / 3.0;
    vec![
        place("NaN place", [f32::NAN; 3]),
        place("+inf place", [f32::INFINITY; 3]),
        place("-inf place", [f32::NEG_INFINITY; 3]),
        place("+1.1e36 m place", [1.1e36; 3]),
        place("-1.1e36 m place", [-1.1e36; 3]),
        Hostile { name: "+MAX/3 curve", place: None, curve: Some(third), clock: None },
        Hostile { name: "-MAX/3 curve", place: None, curve: Some(-third), clock: None },
        clock("+1.1e38 s clock", 1.1e38),
        clock("-1.1e38 s clock", -1.1e38),
    ]
}

/// The track's finish volume (`end`, of the trigger group, which the player and the racers move into) round `at`.
pub(super) fn end_volume(at: Vec3) -> crate::triggers::TriggerVolume {
    use crate::triggers::{IG_TRIGGER, TriggerScope, TriggerVolume, VolumeShape, interaction_mask};
    TriggerVolume {
        name: "end".into(),
        type_text: "trigger".into(),
        groups: IG_TRIGGER,
        interacts: interaction_mask(IG_TRIGGER),
        shape: VolumeShape::Box { half_extents: Vec3::splat(30.0) },
        centre: at,
        rotation: glam::Quat::IDENTITY,
        object: 0,
        instance: 0,
        placement: 0,
        scope: TriggerScope::Track,
    }
}

/// Session executions of a race of one racer (a friend's ghost, the curve's racer) beside a rider on a flat world, as
/// the game runs them: a `RaceBots` event on a course 5 km deep (the curve is not held near its end), the race started
/// after the first execution, the player's crossing at update 100 (the track's `end` volume put round it). Every
/// reader of the racer in the session runs on what the race left: the trigger system's "Touch" in `end`
/// (`BotRace::racers`), the score manager's progress, splits, split gap, finish and results, the racers manager, the
/// latches. Returns the session and racer 0's places and clocks.
fn session_race(h: &Hostile, updates: usize) -> (crate::session::Session, Vec<(Vec3, f32)>) {
    use crate::event::{Course, EventManager, EventSetup, EventType};
    use crate::rider::{Input, TrickInput};
    use crate::session::Session;
    let mut w = world(plane(500.0, 0.0));
    let mut s = RiderState::spawn(&w, Vec3::new(0.0, 50.0, 0.0), Vec3::Z).expect("ground");
    let course = Course { start_y: s.traj.y + 10.0, end_y: s.traj.y - 5000.0 };
    let r = replay(s.traj, |_, poses| {
        for p in poses.iter_mut().skip(6) {
            p.trajectory_position = h.place.unwrap_or(p.trajectory_position);
        }
    });
    let mut race = BotRace { wipeout: Some(flow()), course: Some(course), ..BotRace::default() };
    race.add_friend_ghost(friend_ghost_request(9, "Hostile".into()), r).expect("a race without idles");
    let setup = EventSetup { event_type: Some(EventType::RaceBots), ..EventSetup::new(None, Some(course)) };
    let mut x = Session { bots: Some(race), event: EventManager::new(setup), ..Session::default() };
    let pad = crate::rewind::RewindPad::default();
    let mut out = Vec::new();
    for k in 0..updates {
        if k == 1 {
            // the step's `MsgTriggerRaceStart`, as the simulation hands it on (`Session::simulate_with`)
            x.last_race_start = true;
            if let Some(b) = x.bots.as_mut() {
                b.on_race_start();
            }
            x.event.on_trigger_race_start(&mut x.timer);
        }
        if let Some(b) = x.bots.as_mut().and_then(|r| r.bots.first_mut()).filter(|_| k == 20) {
            b.curve = h.curve.map(level_curve).or(b.curve.take());
            b.clock.seconds = h.clock.unwrap_or(b.clock.seconds);
        }
        if k == 100 {
            w.triggers.volumes.push(end_volume(s.traj));
        }
        x.execute(&mut s, &w, &Input::default(), &TrickInput::default(), 0.0, &pad, None);
        let b = &x.bots.as_ref().expect("the race").bots[0];
        out.push((b.position, b.clock.seconds));
    }
    (x, out)
}

/// A racer at NaN, ±∞ or ±1.1e36 m, or on a clock of ±1.1e38 s, crashes no reader of the session, and each reads it as
/// the console's float math does: the racer's progress is the course's clamp of its height (0 for a NaN height, which
/// no compare passes; 0 or 1 for a height far above or below), its split gap never takes a NaN height (`r.y < low`
/// fails), the player's crossing still finishes the run and builds its result. Every case reaches its racer (a place
/// not finite or huge, or the clock).
#[test]
fn a_racer_at_hostile_places_crashes_no_reader_of_the_session() {
    for h in hostile_cases() {
        let (x, out) = session_race(&h, 220);
        let reached = out.iter().any(|(p, c)| !p.is_finite() || p.abs().max_element() > 1e30 || c.abs() > 1e30);
        assert!(reached, "{}: the racer never left the clean replay: {:?}", h.name, out.last());
        let ev = &x.event;
        let progress = ev.racers.first().map(|r| r.progress);
        assert!(progress.is_some_and(|p| (0.0..=1.0).contains(&p)), "{}: progress {progress:?}", h.name);
        assert!(ev.split_gap.is_finite(), "{}: the split gap {}", h.name, ev.split_gap);
        assert!(ev.finish_ms.is_some(), "{}: the player's crossing did not finish the run", h.name);
        let result = ev.result.as_ref().or(ev.built.as_ref());
        assert!(result.is_some(), "{}: no result (state {:?})", h.name, ev.state);
        let r = ev.racers.first();
        eprintln!(
            "{}: racer at {:?}, progress {progress:?}, finish {:?}; result {result:?}",
            h.name,
            out.last(),
            r.map(|r| r.finish_ms)
        );
    }
}
