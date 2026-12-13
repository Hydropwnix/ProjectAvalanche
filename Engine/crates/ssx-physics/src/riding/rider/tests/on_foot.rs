use super::*;
use crate::foot::FootPad;

fn on_foot_world(slope: f32) -> World {
    let mut w = world(plane(400.0, slope));
    w.switches.on_foot = true;
    w
}

fn press(w: &World, s: &mut RiderState, pad: FootPad) {
    s.foot.pad = pad;
    step(s, w, &Input::default(), DT_TICKS);
    s.foot.pad = FootPad { board: false, jump: false, throw: false, ..pad };
}

const BOARD: FootPad =
    FootPad { stick: Vec2::ZERO, look: Vec2::ZERO, jump: false, sprint: false, throw: false, board: true, gear: false };

fn standing(w: &World) -> RiderState {
    let mut s = RiderState::spawn(w, Vec3::new(0.0, 1.0, 0.0), Vec3::X).expect("ground");
    ride(w, &mut s, &Input::default(), 60, |_| {});
    s
}

#[test]
fn off_the_board_at_a_stop_and_back_on_it_at_a_run() {
    let w = on_foot_world(0.0);
    let mut s = standing(&w);
    press(&w, &mut s, BOARD);
    assert!(s.foot.walk.is_some(), "at a stop the rider gets off");
    s.foot.pad.stick = Vec2::Y;
    ride(&w, &mut s, &Input::default(), 90, |s| {
        assert!((s.position - s.foot.walk.unwrap().feet).length() < 1e-3, "the feet are the rider's place");
    });
    assert!(s.traj.x > 5.0 && s.player_speed > 3.5, "{} {}", s.traj, s.player_speed);
    press(&w, &mut s, BOARD);
    assert!(s.foot.walk.is_none() && s.state == RideState::Riding, "{:?}", s.state);
    assert!(s.velocity.length() * 60.0 > 3.0, "the run goes on on the board: {}", s.velocity * 60.0);
    let x = s.traj.x;
    ride(&w, &mut s, &Input::default(), 30, |s| assert!(!s.janked.janked && s.traj.y > 0.2 && s.traj.y < 1.2));
    assert!(s.traj.x > x + 1.0);
}

#[test]
fn not_off_the_board_while_moving_nor_without_the_rule() {
    let w = on_foot_world(0.0);
    let mut s = moving(&w, Vec3::new(0.0, 1.0, 0.0), Vec3::X, 10.0 / 60.0);
    press(&w, &mut s, BOARD);
    assert!(s.foot.walk.is_none());
    let w = world(plane(100.0, 0.0));
    let mut s = standing(&w);
    press(&w, &mut s, BOARD);
    assert!(s.foot.walk.is_none());
}

#[test]
fn the_run_is_carried_into_the_ride_and_a_stick_gets_it_going() {
    let w = on_foot_world(0.0);
    for (go, held, least) in [(Vec2::Y, Vec2::ZERO, 8.5), (Vec2::ZERO, Vec2::Y, 4.0), (Vec2::ZERO, Vec2::ZERO, -1.0)] {
        let mut s = standing(&w);
        press(&w, &mut s, BOARD);
        s.foot.pad.stick = go;
        ride(&w, &mut s, &Input::default(), 150, |_| {});
        press(&w, &mut s, FootPad { stick: held, ..BOARD });
        let (mut most, mut before) = (0.0f32, s.velocity.length() * 60.0);
        for _ in 0..50 {
            step(&mut s, &w, &Input::default().with_stick(held), DT_TICKS);
            let now = s.velocity.length() * 60.0;
            assert!(now - before < 2.5, "no jolt: {before} to {now}");
            (most, before) = (most.max(now), now);
        }
        assert!(most > least && (least > 0.0 || most < 1.5), "{go} {held}: {most}");
    }
}

#[test]
fn back_on_the_board_in_the_air_flies_on() {
    let w = on_foot_world(0.0);
    let mut s = standing(&w);
    press(&w, &mut s, BOARD);
    s.foot.pad = FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() };
    ride(&w, &mut s, &Input::default(), 90, |_| {});
    let held = s.foot.pad;
    press(&w, &mut s, FootPad { jump: true, ..held });
    ride(&w, &mut s, &Input::default(), 8, |_| {});
    press(&w, &mut s, FootPad { board: true, ..held });
    assert!(s.foot.walk.is_none() && s.in_air(), "{:?}", s.state);
    ride(&w, &mut s, &Input::default(), 60, |_| {});
    assert!(!s.in_air() && s.velocity.x * 60.0 > 2.0, "{:?} {}", s.state, s.velocity * 60.0);
}

#[test]
fn the_wingsuit_flies_off_a_fall_and_folds_back_to_the_feet() {
    let w = on_foot_world(0.3);
    let mut s = standing(&w);
    press(&w, &mut s, BOARD);
    ride(&w, &mut s, &Input::default(), 60, |_| {});
    let started = |s: &mut RiderState, n: usize| {
        let x = || StepContext {
            flow: crate::death::GameFlowFlags { race_proper_started: true, ..Default::default() },
            ..StepContext::default()
        };
        for _ in 0..n {
            step_full(s, &w, &Input::default(), &TrickInput::default(), DT_TICKS, x());
        }
    };
    let walk = s.foot.walk.as_mut().expect("on foot");
    (walk.feet, walk.velocity, walk.grounded) = (walk.feet + Vec3::Y * 120.0, Vec3::X * 8.0, false);
    started(&mut s, 10);
    assert!(s.foot.walk.is_some_and(|w| !w.grounded));
    s.foot.pad.gear = true;
    started(&mut s, 40);
    assert!(s.foot.flying.is_some() && s.foot.walk.is_none() && s.state.is_wingsuit(), "{:?}", s.state);
    s.foot.pad.gear = false;
    started(&mut s, 40);
    assert!(s.foot.flying.is_none() && s.foot.walk.is_some_and(|w| !w.grounded), "{:?}", s.state);
    // Opened again before it lands, it is as worn as it was, and goes on from where and as fast as the rider is.
    let (used, at, v) = (s.wingsuit.time, s.traj, s.traj_velocity);
    assert!(used > 20.0, "{used}");
    s.foot.pad.gear = true;
    started(&mut s, 1);
    assert!(s.foot.flying.is_some() && (s.traj - at - v * DT_TICKS).length() < 0.05, "{} {at} {v}", s.traj);
    assert!((s.traj_velocity - v).length() * 30.0 < 1.0, "{} {v}", s.traj_velocity);
    started(&mut s, 12);
    assert!(s.state.is_wingsuit() && s.wingsuit.time > used, "{} {used}", s.wingsuit.time);
    s.foot.pad.gear = false;
    started(&mut s, 400);
    assert!(s.foot.walk.is_some_and(|w| w.grounded) && !s.janked.janked, "{:?}", s.foot.walk);
}
