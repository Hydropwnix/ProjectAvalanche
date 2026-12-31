//! The holograms' slots (no game files: a replay down x, the `bot_catchup/E54AEB82` curve transcribed).

use super::*;
use ssx_assets::ghosts::{GhostPose, Track};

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

/// 31 samples 1/3 s apart (0 … 10 s), sinking 3 m and moving 5 m along x a sample.
fn replay() -> GhostReplay {
    let times: Vec<f32> = (0..31u8).map(|k| f32::from(k) / 3.0).collect();
    let points: Vec<[f32; 3]> = (0..31u8).map(|k| [5.0 * f32::from(k), -3.0 * f32::from(k), 0.0]).collect();
    let header = ssx_formats::ghost::UserHeader { gamertag: "Rival".into(), gear_flags: 0, score: 0, build: 0 };
    GhostReplay {
        id: 7,
        header,
        posi: Track { times: times.clone(), samples: points.clone() },
        gmpy: Track { times: times.clone(), samples: points.iter().map(|&p| pose(p)).collect() },
        scor: Track { times, samples: vec![0.0; 31] },
    }
}

/// `bot_catchup/E54AEB82` (attribdb.vlt): 7 points from 50 m behind to 50 m ahead.
fn e54aeb82() -> CatchUpCurve {
    let xs = [-50.0, -33.333_336, -16.666_668, 0.0, 16.666_656, 33.333_33, 50.0];
    let ys = [2.0, 2.0, 1.5, 1.2, 1.2, 0.8, 0.5];
    CatchUpCurve::new(xs.into_iter().zip(ys).collect()).expect("the disc's curve")
}

const DT: f32 = 1.0 / 60.0;

/// Without a curve the factor is 1 and the clock the feed's own sum, rounded as `fmadds` rounds it; nothing runs
/// before the race start.
#[test]
fn without_a_curve_the_clock_is_the_feeds_sum() {
    let r = replay();
    let mut s = Slot::new(&r);
    s.feed(&r, None, false, DT);
    assert_eq!((s.running, s.clock.seconds, s.advance), (false, 0.0, 0.0));
    let mut sum = 0.0f32;
    for k in 0..120 {
        s.feed(&r, None, k == 0, DT);
        sum = 1.0f32.mul_add(DT, sum);
        assert_eq!((s.factor, s.clock.seconds.to_bits()), (1.0, sum.to_bits()), "feed {k}");
    }
    assert!(s.place(None).is_some_and(|p| p.x > 0.0), "the entity moved with the playback");
}

/// The factor reads the inputs the racers' loop last wrote: the reset's lead 0 and height left `f32::MAX` (the curve's
/// 1.2 unclamped) at the first feed, then the lead and height of the place the last feed left.
#[test]
fn the_factor_reads_the_racers_loop_before() {
    let (r, c) = (replay(), e54aeb82());
    let course = Course { start_y: 10.0, end_y: -5000.0 };
    let mut s = Slot::new(&r);
    s.feed(&r, Some(&c), true, DT);
    assert_eq!(s.factor.to_bits(), c.eval(0.0).to_bits());
    let mut scored = 0;
    for k in 0..200 {
        let (lead, height_left) = (s.lead, s.height_left);
        let player_y = -0.1 * k as f32;
        let y = s.place(None).map(|p| p.y);
        s.score(Some(course), y, player_y);
        if let Some(y) = y {
            let (_, l, h) = racer_course_inputs(&course, y, player_y);
            assert_eq!((s.lead, s.height_left), (l, h));
            scored += 1;
        }
        s.feed(&r, Some(&c), false, DT);
        if !s.kept {
            let want = catch_up_factor(Some(&c), s.lead, s.height_left, false);
            assert_eq!(s.factor.to_bits(), want.to_bits(), "feed {k} after the loop's ({lead}, {height_left})");
        }
    }
    assert!(scored > 190, "the racer had a place from its first blocks on: {scored}");
    assert!(s.factor != 1.2, "the lead moved the factor: {}", s.factor);
}

/// The head's touch in `end` finishes the racer in the loop: its inputs stand from then on and its factor is 1.
#[test]
fn a_finished_racer_runs_at_one_and_keeps_its_inputs() {
    let (r, c) = (replay(), e54aeb82());
    let course = Course { start_y: 10.0, end_y: -5000.0 };
    let mut s = Slot::new(&r);
    s.feed(&r, Some(&c), true, DT);
    for _ in 0..30 {
        s.score(Some(course), s.place(None).map(|p| p.y), 0.0);
        s.feed(&r, Some(&c), false, DT);
    }
    s.touch(true);
    s.score(Some(course), s.place(None).map(|p| p.y), 0.0);
    let inputs = (s.lead, s.height_left);
    assert!(s.finished && inputs.0 > 1.0, "the racer below the player, so ahead of them: {inputs:?}");
    for _ in 0..30 {
        s.feed(&r, Some(&c), false, DT);
        s.score(Some(course), s.place(None).map(|p| p.y), 0.0);
        assert_eq!((s.factor, (s.lead, s.height_left)), (1.0, inputs));
    }
}

/// At the replay's end the racer is kept: no more feeds, its clock standing, its entity at the last block.
#[test]
fn the_replays_end_keeps_the_racer_on_a_standing_clock() {
    let r = replay();
    let mut s = Slot::new(&r);
    for k in 0..700 {
        s.feed(&r, None, k == 0, DT);
    }
    assert!(s.kept, "the clock {} passed the replay's 10 s", s.clock.seconds);
    let (clock, place) = (s.clock.seconds, s.place(None));
    s.feed(&r, None, false, DT);
    assert_eq!((s.clock.seconds, s.advance, s.place(None)), (clock, 0.0, place));
    // the next race start plays it again from 0
    s.feed(&r, None, true, DT);
    assert!(!s.kept && s.clock.seconds == DT, "{}", s.clock.seconds);
}

fn execution(steps: u64, now: f32) -> Execution {
    Execution { steps, now, race_start: false, running: false, waiting: false, rewinding: false, idle: true }
}

/// The executions' hand-over: the feed's dt is the clock's change, the race start reaches the next execution's head,
/// the racers' loop runs while the score manager began in state 1 (from its own race start on) and not rewinding; a
/// respawn's idle event or a restart resets the slots, an idle event before any start does not.
#[test]
fn the_slots_take_each_execution_once_in_the_sessions_order() {
    let mut f = FeedState::default();
    assert_eq!(f.take(&execution(0, 0.0)), Take::Nothing);
    assert_eq!(f.take(&execution(1, 0.0)), Take::Step { dt: 0.0, race_start: false, score: false });
    assert_eq!(f.take(&execution(1, 0.0)), Take::Nothing, "the same execution again");
    let start = Execution { race_start: true, running: true, idle: false, ..execution(2, 0.0) };
    assert_eq!(f.take(&start), Take::Step { dt: 0.0, race_start: false, score: true });
    let run = Execution { running: true, idle: false, ..execution(3, 0.016) };
    assert_eq!(f.take(&run), Take::Step { dt: 0.016, race_start: true, score: true });
    let back = Execution { rewinding: true, ..run };
    assert_eq!(
        f.take(&Execution { steps: 4, now: 0.032, ..back }),
        Take::Step { dt: 0.016, race_start: false, score: false }
    );
    let crossed = Execution { running: false, idle: false, ..execution(5, 0.048) };
    assert!(matches!(f.take(&crossed), Take::Step { score: true, .. }), "the crossing's update began in state 1");
    let after = Execution { idle: false, ..execution(6, 0.064) };
    assert!(matches!(f.take(&after), Take::Step { score: false, .. }));
    assert_eq!(f.take(&execution(7, 0.0)), Take::Reset, "the respawn's idle event");
    assert_eq!(f.take(&execution(8, 0.0)), Take::Step { dt: 0.0, race_start: false, score: false });
    assert_eq!(f.take(&execution(2, 0.0)), Take::Reset, "a restart's steps");
}
