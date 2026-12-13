use super::*;

const PRESS: KeyState = KeyState { held: true, pressed: true, released: false };
const STILL: KeyState = KeyState { held: true, pressed: false, released: false };
const UP: KeyState = KeyState { held: false, pressed: false, released: true };
const TAP: KeyState = KeyState { held: false, pressed: true, released: true };
const AGAIN: KeyState = KeyState { held: true, pressed: true, released: true };

fn step(h: &mut HeardKeys, now: &[(&'static str, KeyState)], deaf: bool, riding: bool) -> Vec<(&'static str, bool)> {
    let mut got = Vec::new();
    h.step(now, deaf, riding, &mut |k, d| {
        got.push((k, d));
        true
    });
    got
}

#[test]
fn a_press_is_heard_once_and_its_release_when_let_go() {
    let mut h = HeardKeys::default();
    assert_eq!(step(&mut h, &[("f5", PRESS)], false, false), [("f5", true)]);
    assert_eq!(step(&mut h, &[("f5", STILL)], false, false), []);
    assert_eq!(step(&mut h, &[("f5", STILL)], false, false), [], "held: no repeat");
    assert_eq!(step(&mut h, &[("f5", AGAIN)], false, false), [("f5", false), ("f5", true)]);
    assert_eq!(step(&mut h, &[("f5", UP)], false, false), [("f5", false)]);
    assert_eq!(step(&mut h, &[("g", TAP)], false, false), [("g", true), ("g", false)]);
    assert_eq!(step(&mut h, &[("enter", PRESS), ("enter", KeyState::default())], false, false), [("enter", true)]);
    assert_eq!(step(&mut h, &[("enter", UP), ("enter", PRESS)], false, false), [], "the other Enter holds it");
    assert_eq!(step(&mut h, &[("enter", AGAIN), ("enter", STILL)], false, false), [], "still held by the other");
    assert_eq!(step(&mut h, &[("enter", AGAIN), ("enter", UP)], false, false), [("enter", false), ("enter", true)]);
    assert_eq!(step(&mut h, &[("enter", UP), ("enter", KeyState::default())], false, false), [("enter", false)]);
}

#[test]
fn every_press_heard_gets_its_release() {
    let mut h = HeardKeys::default();
    step(&mut h, &[("up", PRESS), ("mouse1", PRESS)], false, false);
    let mut gone = step(&mut h, &[("up", STILL), ("mouse1", STILL)], true, false);
    gone.sort_unstable();
    assert_eq!(gone, [("mouse1", false), ("up", false)]);
    assert_eq!(step(&mut h, &[("up", STILL)], false, false), [], "still down after the field: not pressed again");
    assert_eq!(step(&mut h, &[("up", UP)], false, false), []);
    assert_eq!(step(&mut h, &[("w", PRESS), ("del", PRESS)], false, false), [("w", true), ("del", true)]);
    assert_eq!(step(&mut h, &[("w", STILL), ("del", STILL)], false, true), [("w", false)], "the ride reads W");
    let ride = [("w", AGAIN), ("s", PRESS), ("mouse2", PRESS), ("del", STILL)];
    assert_eq!(step(&mut h, &ride, false, true), [("mouse2", true)], "W and S are the ride's, the mouse is not");
    let after = [("pad_a", PRESS), ("del", STILL), ("mouse2", STILL), ("w", STILL)];
    assert_eq!(step(&mut h, &after, false, false), [("pad_a", true)], "W held into the menus: no press");
    let mut gone = step(&mut h, &[], false, false);
    gone.sort_unstable();
    assert_eq!(gone, [("del", false), ("mouse2", false), ("pad_a", false)], "no source holds them");
    let mut full = HeardKeys::default();
    let mut got = Vec::new();
    full.step(&[("f6", PRESS)], false, false, &mut |k, d| {
        got.push((k, d));
        !d
    });
    full.step(&[("f6", UP)], false, false, &mut |k, d| {
        got.push((k, d));
        true
    });
    assert_eq!(got, [("f6", true)], "the refused press: no release");
}

#[test]
fn the_left_stick_is_the_d_pad_as_the_menus_reader_takes_it() {
    let dirs = |last: [f32; 2], cur: [f32; 2]| stick_dpad(last, cur).0;
    assert_eq!(dirs([0.0, 0.0], [0.0, 0.41]), [false, true, false, false]);
    assert_eq!(dirs([0.0, 0.0], [0.9, -0.9]), [true, false, false, false], "both new: the vertical");
    assert_eq!(dirs([0.0, 0.0], [-0.39, 0.4]), [false, true, false, false], "an f32 0.4 is past the double 0.4");
    assert_eq!(dirs([-0.5, 0.0], [-0.6, 0.7]), [false, false, true, false], "the horizontal held keeps it");
    assert_eq!(dirs([0.0, 0.5], [-0.6, 0.7]), [false, true, false, false], "the vertical held keeps it");
    assert_eq!(stick_dpad([0.0, 0.5], [-0.6, 0.7]).1, [0.0, 0.7], "the dropped axis zeroed in the read");
    let mut h = HeardKeys::default();
    let pad = Entity::from_raw_u32(7).unwrap();
    let at = |h: &mut HeardKeys, v: Vec2, deaf: bool| {
        let now = h.sticks(&[(pad, v)]);
        step(h, &now, deaf, false)
    };
    assert_eq!(at(&mut h, Vec2::new(0.0, 0.8), false), [("dp_up", true)]);
    assert_eq!(at(&mut h, Vec2::new(0.0, 0.9), false), []);
    assert_eq!(at(&mut h, Vec2::new(0.1, 0.0), false), [("dp_up", false)]);
    assert_eq!(at(&mut h, Vec2::new(-0.7, 0.0), false), [("dp_left", true)]);
    assert_eq!(at(&mut h, Vec2::new(-0.7, 0.0), true), [("dp_left", false)], "the focus lost");
    assert_eq!(at(&mut h, Vec2::new(-0.8, 0.0), false), [], "still past: no press");
    assert_eq!(at(&mut h, Vec2::new(0.0, 0.0), false), []);
    assert_eq!(at(&mut h, Vec2::new(-0.7, 0.0), false), [("dp_left", true)]);
    let now = h.sticks(&[]);
    assert_eq!(step(&mut h, &now, false, false), [("dp_left", false)], "the gamepad gone");
}

#[test]
fn the_wheel_s_notches_are_taps() {
    let mut h = HeardKeys::default();
    let mut got = Vec::new();
    let mut sink = |k: &'static str, d: bool| {
        got.push((k, d));
        true
    };
    h.wheel(2.0, 0.0, &mut sink);
    h.wheel(0.0, 30.0, &mut sink);
    h.wheel(0.0, 15.0, &mut sink);
    h.wheel(0.0, -30.0, &mut sink);
    h.wheel(0.0, -20.0, &mut sink);
    h.wheel(-1000.0, 0.0, &mut sink);
    h.wheel(f32::NAN, f32::INFINITY, &mut sink);
    let up = got.iter().filter(|(k, d)| *k == "wheel_up" && *d).count();
    let dn = got.iter().filter(|(k, d)| *k == "wheel_dn" && *d).count();
    assert_eq!((up, dn), (3, 1 + 16));
    assert_eq!(got.len(), 2 * (3 + 17));
}
