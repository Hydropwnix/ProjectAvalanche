use super::*;

fn pad(sticks: [f32; 4], down: &[usize]) -> PadValues {
    let mut v = PadValues { connected: true, sticks, ..PadValues::default() };
    for &b in down {
        v.buttons[b] = 1.0;
    }
    v
}

fn polled(pads: &[(usize, PadValues)]) -> [PadValues; DEVICES] {
    let mut all = [PadValues::default(); DEVICES];
    for &(d, v) in pads {
        all[d] = v;
    }
    all
}

#[test]
fn the_players_pad_and_the_keyboard_are_read() {
    let kb = usize::from(KEYBOARD_DEVICE);
    let p = polled(&[
        (0, pad([0.3, 0.0, 0.0, f32::NAN], &[])),
        (1, pad([-1.0; 4], &[r::A])),
        (kb, pad([-0.5, 1.0, 0.0, 0.0], &[r::B])),
    ]);
    let (sticks, buttons) = controls(&p, Some(0)).unwrap();
    assert_eq!(sticks, [-0.5, 1.0, 0.0, 0.0]);
    assert_eq!((buttons[r::A], buttons[r::B]), (0.0, 1.0), "pad 1 is not the player's");
    let (sticks, buttons) = controls(&p, None).unwrap();
    assert_eq!((sticks, buttons[r::A]), ([-1.0; 4], 1.0), "no sign-in: every pad");
    assert!(controls(&p, Some(2)).is_none(), "the player's pad is gone");
}

#[test]
fn the_controls_move_shoot_and_close() {
    let step = 1.0 / 30.0;
    let none = [0.0; r::BUTTONS];
    let mut o = Open::new();
    let mut held = none;
    held[r::A] = 1.0;
    assert!(!o.read([1.0, -1.0, 0.0, -1.0], held, step));
    assert_eq!(o.shots, 0, "the A that opened the camera");
    let m = std::mem::take(&mut o.moves);
    assert_eq!((m.yaw, m.pitch, m.distance), (YAW_RATE * step, -PITCH_RATE * step, DISTANCE_RATE * step));
    assert!(!o.read([0.15, -0.19, 0.0, 0.0], none, step));
    assert_eq!(std::mem::take(&mut o.moves), Moves::default(), "inside the dead zone");
    let mut triggers = none;
    triggers[r::LEFT_TRIGGER] = 0.5;
    triggers[r::DPAD_LEFT] = 1.0;
    triggers[r::RIGHT_SHOULDER] = 1.0;
    assert!(!o.read([1.0, 0.0, 0.0, 0.0], triggers, step));
    let m = std::mem::take(&mut o.moves);
    assert_eq!((m.yaw, m.distance, m.fov), (0.0, DISTANCE_RATE * step, -0.5 * FOV_RATE * step));
    assert!(!o.read([0.0; 4], held, step));
    assert_eq!(o.shots, 1, "a new press");
    let mut back = none;
    back[r::B] = 1.0;
    assert!(!o.read([0.0; 4], back, step), "B down: not yet");
    assert!(o.read([0.0; 4], none, step), "B released: closed");
    let mut fresh = Open::new();
    assert!(!fresh.read([0.0; 4], back, step) && !fresh.read([0.0; 4], none, step), "a B held from before is no press");
}
