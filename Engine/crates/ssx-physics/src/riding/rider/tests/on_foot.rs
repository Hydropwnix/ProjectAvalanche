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
    FootPad { stick: Vec2::ZERO, look: Vec2::ZERO, jump: false, sprint: false, throw: false, board: true };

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
    ride(&w, &mut s, &Input::default(), 60, |s| {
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
fn back_on_the_board_in_the_air_flies_on() {
    let w = on_foot_world(0.0);
    let mut s = standing(&w);
    press(&w, &mut s, BOARD);
    s.foot.pad = FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() };
    ride(&w, &mut s, &Input::default(), 40, |_| {});
    let held = s.foot.pad;
    press(&w, &mut s, FootPad { jump: true, ..held });
    ride(&w, &mut s, &Input::default(), 8, |_| {});
    press(&w, &mut s, FootPad { board: true, ..held });
    assert!(s.foot.walk.is_none() && s.in_air(), "{:?}", s.state);
    ride(&w, &mut s, &Input::default(), 60, |_| {});
    assert!(!s.in_air() && s.velocity.x * 60.0 > 2.0, "{:?} {}", s.state, s.velocity * 60.0);
}
