use super::*;

const STEP: f64 = 1.0 / 30.0;

const ALL: [bool; DEVICES] = [true; DEVICES];

fn posts(p: &mut InputProvider) -> Vec<(Button, bool, u8)> {
    std::mem::take(&mut p.queue).into_iter().map(|(Input::Button { button, down }, d)| (button, down, d)).collect()
}

fn pad_frame(r: &mut PadReader, slot: usize, b: ButtonFrame, ms: f64) {
    let mut f = DeviceFrame { triggers: Some([0.0; 2]), ..DeviceFrame::default() };
    f.buttons[slot] = b;
    r.set_frame(0, f);
    r.frame(ms / 1000.0, STEP);
}

const HELD: ButtonFrame = ButtonFrame { held: true, pressed: true, released: false };
const STILL: ButtonFrame = ButtonFrame { held: true, pressed: false, released: false };
const UP: ButtonFrame = ButtonFrame { held: false, pressed: false, released: true };
const TAP: ButtonFrame = ButtonFrame { held: false, pressed: true, released: true };

fn update(r: &mut PadReader, cx: ReadContext, out: &mut InputProvider) -> Vec<(Button, bool, u8)> {
    r.poll(ALL);
    r.read(cx, out);
    posts(out)
}

#[test]
fn a_tap_inside_one_update_is_read_only_when_a_poll_may_fall_in_it() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    pad_frame(&mut r, A, TAP, 16.7);
    assert_eq!(update(&mut r, cx, &mut out), []);
    pad_frame(&mut r, A, ButtonFrame::default(), 16.7);
    assert_eq!(update(&mut r, cx, &mut out), []);

    let (mut r, mut out) = (PadReader::default(), InputProvider::default());
    pad_frame(&mut r, A, TAP, 50.0);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalOne, true, 0)]);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalOne, false, 0)]);
}

#[test]
fn a_press_held_across_the_lock_is_a_press_at_the_first_read_after_it() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    update(&mut r, cx, &mut out);
    pad_frame(&mut r, B, HELD, 33.3);
    r.poll(ALL);
    pad_frame(&mut r, B, STILL, 33.3);
    r.poll(ALL);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalTwo, true, 0)]);
    assert_eq!(update(&mut r, cx, &mut out), [], "held: no second press");
}

#[test]
fn a_press_and_release_inside_the_lock_cancel() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    update(&mut r, cx, &mut out);
    pad_frame(&mut r, A, HELD, 33.3);
    r.poll(ALL);
    pad_frame(&mut r, A, UP, 33.3);
    r.poll(ALL);
    assert_eq!(update(&mut r, cx, &mut out), []);
    pad_frame(&mut r, A, HELD, 33.3);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalOne, true, 0)]);
    pad_frame(&mut r, A, UP, 33.3);
    r.poll(ALL);
    pad_frame(&mut r, A, HELD, 33.3);
    r.poll(ALL);
    assert_eq!(update(&mut r, cx, &mut out), []);
}

#[test]
fn a_value_presses_at_one_half_and_releases_below_it() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    let trigger = |r: &mut PadReader, lt: f32| {
        r.set_frame(0, DeviceFrame { triggers: Some([lt, 0.0]), ..DeviceFrame::default() });
        r.frame(STEP, STEP);
    };
    for (lt, expect) in [
        (0.49, vec![]),
        (0.5, vec![(Button::LeftTrigger, true, 0)]),
        (0.9, vec![]),
        (0.5, vec![(Button::LeftTrigger, false, 0)]),
        (0.6, vec![]),
        (0.0, vec![(Button::LeftTrigger, false, 0)]),
        (0.5, vec![(Button::LeftTrigger, true, 0)]),
        (0.4, vec![]),
    ] {
        trigger(&mut r, lt);
        assert_eq!(update(&mut r, cx, &mut out), expect, "LT {lt}");
    }
}

#[test]
fn the_left_stick_is_the_d_pad_with_its_releases() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    let stick = |r: &mut PadReader, x: f32, y: f32| {
        r.set_frame(0, DeviceFrame { triggers: Some([0.0; 2]), sticks: [x, y, 0.0, 0.0], ..DeviceFrame::default() });
        r.frame(STEP, STEP);
    };
    let d = |b: Button, down: bool| (b, down, 0u8);
    for ((x, y), expect) in [
        ((0.0, 0.5), vec![d(Button::DpadUp, true)]),
        ((0.9, 0.6), vec![]),
        ((0.9, 0.1), vec![d(Button::DpadUp, false), d(Button::DpadRight, true)]),
        ((0.9, -0.9), vec![]),
        ((0.0, 0.0), vec![d(Button::DpadRight, false)]),
        ((-0.8, -0.8), vec![d(Button::DpadDown, true)]),
        ((-0.8, 0.0), vec![d(Button::DpadDown, false), d(Button::DpadLeft, true)]),
        ((0.0, 0.0), vec![d(Button::DpadLeft, false)]),
    ] {
        stick(&mut r, x, y);
        assert_eq!(update(&mut r, cx, &mut out), expect, "stick ({x}, {y})");
    }
    stick(&mut r, 0.0, 0.4);
    assert_eq!(update(&mut r, cx, &mut out), [d(Button::DpadUp, true)], "0.4f32 is above the double 0.4");
}

#[test]
fn a_held_direction_is_one_press_until_its_release() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    pad_frame(&mut r, DPAD_DOWN, HELD, 16.7);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DpadDown, true, 0)]);
    for i in 0..90 {
        pad_frame(&mut r, DPAD_DOWN, STILL, 16.7);
        if i % 2 == 1 {
            assert_eq!(update(&mut r, cx, &mut out), []);
        }
    }
    pad_frame(&mut r, DPAD_DOWN, UP, 16.7);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DpadDown, false, 0)]);
}

#[test]
fn the_players_pad_disconnected_posts_disconnect_at_every_read() {
    let (mut r, mut out) = (PadReader::default(), InputProvider::default());
    let cx = ReadContext { disconnect: Some(0), ..ReadContext::default() };
    pad_frame(&mut r, A, HELD, 33.3);
    let mut connected = ALL;
    connected[0] = false;
    for _ in 0..2 {
        r.poll(connected);
        r.read(cx, &mut out);
        assert_eq!(posts(&mut out), [(Button::Disconnect, true, 0)]);
    }
    assert_eq!(update(&mut r, ReadContext::default(), &mut out), [(Button::DigitalOne, true, 0)], "back, A held");

    let (mut r, mut out) = (PadReader::default(), InputProvider::default());
    let cx = ReadContext { active_pad: Some(1), disconnect: Some(0), search: false };
    pad_frame(&mut r, A, HELD, 33.3);
    r.poll(connected);
    r.read(cx, &mut out);
    assert_eq!(posts(&mut out), []);
}

#[test]
fn after_the_sign_in_only_the_players_pad_and_the_keyboard_are_read() {
    let (mut r, mut out) = (PadReader::default(), InputProvider::default());
    let held = |slot: usize| {
        let mut f = DeviceFrame::default();
        f.buttons[slot] = HELD;
        f
    };
    r.set_frame(0, held(A));
    r.set_frame(1, held(B));
    r.set_frame(usize::from(KEYBOARD_DEVICE), held(START));
    r.frame(STEP, STEP);
    let cx = ReadContext { active_pad: Some(1), ..ReadContext::default() };
    let k = KEYBOARD_DEVICE;
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalTwo, true, 1), (Button::Start, true, k)]);
}

#[test]
fn a_scripted_press_is_held_for_one_poll() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    assert!(r.pulse(0, Button::DigitalThree));
    assert!(!r.pulse(0, Button::Disconnect));
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalThree, true, 0)]);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalThree, false, 0)]);
    assert!(r.pulse(0, Button::DpadLeft));
    r.poll(ALL);
    assert_eq!(update(&mut r, cx, &mut out), [], "polled and gone before the read");
}

#[test]
fn the_right_stick_click_is_the_search_only_with_one() {
    let (mut r, mut out) = (PadReader::default(), InputProvider::default());
    pad_frame(&mut r, RIGHT_STICK_CLICK, HELD, 33.3);
    assert_eq!(update(&mut r, ReadContext::default(), &mut out), []);
    pad_frame(&mut r, RIGHT_STICK_CLICK, UP, 33.3);
    assert_eq!(update(&mut r, ReadContext::default(), &mut out), []);
    let search = ReadContext { search: true, ..ReadContext::default() };
    pad_frame(&mut r, RIGHT_STICK_CLICK, HELD, 33.3);
    assert_eq!(update(&mut r, search, &mut out), [(Button::Ras, true, 0)]);
    pad_frame(&mut r, LEFT_STICK_CLICK, HELD, 33.3);
    assert_eq!(update(&mut r, search, &mut out), [(Button::Ras, false, 0)]);
}

#[test]
fn the_pads_cleared_read_as_released_until_the_next_poll() {
    let (mut r, mut out, cx) = (PadReader::default(), InputProvider::default(), ReadContext::default());
    pad_frame(&mut r, A, HELD, 33.3);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalOne, true, 0)]);
    r.clear_pads();
    r.read(cx, &mut out);
    assert_eq!(posts(&mut out), [(Button::DigitalOne, false, 0)]);
    assert_eq!(update(&mut r, cx, &mut out), [(Button::DigitalOne, true, 0)]);
}
