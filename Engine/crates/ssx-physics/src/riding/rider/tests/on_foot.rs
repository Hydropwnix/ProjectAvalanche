use super::*;
use crate::foot::{FootPad, FootState};

fn on_foot_world(slope: f32) -> World {
    let mut w = world(plane(400.0, slope));
    w.switches.on_foot = true;
    w
}

fn foot(s: &mut RiderState) -> &mut FootState {
    s.foot.get_or_insert_with(Default::default)
}

fn walk(s: &RiderState) -> crate::foot::Walk {
    s.foot.as_ref().and_then(|f| f.walk).expect("on foot")
}

fn press(w: &World, s: &mut RiderState, pad: FootPad) {
    foot(s).pad = pad;
    step(s, w, &Input::default(), DT_TICKS);
    foot(s).pad = FootPad { board: false, jump: false, throw: false, ..pad };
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
    assert!(s.walking(), "at a stop the rider gets off");
    foot(&mut s).pad.stick = Vec2::Y;
    ride(&w, &mut s, &Input::default(), 90, |s| {
        assert!((s.position - walk(s).feet).length() < 1e-3, "the feet are the rider's place");
    });
    assert!(s.traj.x > 5.0 && s.player_speed > 3.5, "{} {}", s.traj, s.player_speed);
    press(&w, &mut s, BOARD);
    assert!(!s.walking() && s.state == RideState::Riding, "{:?}", s.state);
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
    assert!(!s.walking());
    let w = world(plane(100.0, 0.0));
    let mut s = standing(&w);
    press(&w, &mut s, BOARD);
    assert!(!s.walking());
}

#[test]
fn without_the_rule_a_rider_holds_no_state_on_foot() {
    assert!(std::mem::size_of_val(&RiderState::spawn(&world(plane(100.0, 0.0)), Vec3::Y, Vec3::X).unwrap().foot) <= 8);
    let w = world(plane(100.0, 0.0));
    let mut s = standing(&w);
    ride(&w, &mut s, &Input::default().with_stick(Vec2::Y), 60, |s| assert!(s.foot.is_none()));
    let w = on_foot_world(0.0);
    let s = standing(&w);
    assert!(s.foot.is_some(), "the rule's first step makes it");
}

#[test]
fn the_same_controls_walk_the_same_way() {
    let w = on_foot_world(0.2);
    let run = || {
        let mut s = standing(&w);
        press(&w, &mut s, BOARD);
        let pads = [
            FootPad { stick: Vec2::new(0.3, 1.0), sprint: true, ..FootPad::default() },
            FootPad { stick: Vec2::new(-1.0, 0.2), jump: true, ..FootPad::default() },
            FootPad { stick: Vec2::Y, throw: true, look: Vec2::X, ..FootPad::default() },
            FootPad::default(),
        ];
        let mut seen = Vec::new();
        for (k, pad) in pads.iter().cycle().take(240).enumerate() {
            foot(&mut s).pad = FootPad { jump: pad.jump && k % 7 == 0, ..*pad };
            step(&mut s, &w, &Input::default(), DT_TICKS);
            let f = s.foot.as_ref().unwrap();
            seen.push((f.walk, f.balls, s.traj.to_array().map(f32::to_bits)));
        }
        seen
    };
    assert_eq!(run(), run());
}

#[test]
fn the_run_is_carried_into_the_ride_and_a_stick_gets_it_going() {
    let w = on_foot_world(0.0);
    for (go, held, least) in [(Vec2::Y, Vec2::ZERO, 8.5), (Vec2::ZERO, Vec2::Y, 4.0), (Vec2::ZERO, Vec2::ZERO, -1.0)] {
        let mut s = standing(&w);
        press(&w, &mut s, BOARD);
        foot(&mut s).pad.stick = go;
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
    foot(&mut s).pad = FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() };
    ride(&w, &mut s, &Input::default(), 90, |_| {});
    let held = foot(&mut s).pad;
    press(&w, &mut s, FootPad { jump: true, ..held });
    ride(&w, &mut s, &Input::default(), 8, |_| {});
    press(&w, &mut s, FootPad { board: true, ..held });
    assert!(!s.walking() && s.in_air(), "{:?}", s.state);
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
    let walk_of = |s: &RiderState| s.foot.as_ref().and_then(|f| f.walk);
    let w0 = foot(&mut s).walk.as_mut().expect("on foot");
    (w0.feet, w0.velocity, w0.grounded) = (w0.feet + Vec3::Y * 120.0, Vec3::X * 8.0, false);
    started(&mut s, 10);
    assert!(walk_of(&s).is_some_and(|w| !w.grounded));
    foot(&mut s).pad.gear = true;
    started(&mut s, 40);
    assert!(s.flying_off_foot() && !s.walking() && s.state.is_wingsuit(), "{:?}", s.state);
    foot(&mut s).pad.gear = false;
    started(&mut s, 40);
    assert!(!s.flying_off_foot() && walk_of(&s).is_some_and(|w| !w.grounded), "{:?}", s.state);
    let (used, at, v) = (s.wingsuit.time, s.traj, s.traj_velocity);
    assert!(used > 20.0, "{used}");
    foot(&mut s).pad.gear = true;
    started(&mut s, 1);
    assert!(s.flying_off_foot() && (s.traj - at - v * DT_TICKS).length() < 0.05, "{} {at} {v}", s.traj);
    assert!((s.traj_velocity - v).length() * 30.0 < 1.0, "{} {v}", s.traj_velocity);
    started(&mut s, 12);
    assert!(s.state.is_wingsuit() && s.wingsuit.time > used, "{} {used}", s.wingsuit.time);
    foot(&mut s).pad.gear = false;
    started(&mut s, 400);
    assert!(walk_of(&s).is_some_and(|w| w.grounded) && !s.janked.janked, "{:?}", walk_of(&s));
}
