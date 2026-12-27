use ssx_ui::game::input::reader::PadReader;

use super::*;

const PRESS: ButtonFrame = ButtonFrame { held: true, pressed: true, released: false };
const STILL: ButtonFrame = ButtonFrame { held: true, pressed: false, released: false };
const UP: ButtonFrame = ButtonFrame { held: false, pressed: false, released: true };
const REST: ButtonFrame = ButtonFrame { held: false, pressed: false, released: false };

fn holding() -> MenuCapture {
    let mut c = MenuCapture::default();
    c.scripts_say(Some(0));
    c.frame(None, None, Place::Menus);
    assert!(c.held());
    c
}

fn pad(slot: usize, b: ButtonFrame) -> DeviceFrame {
    let mut f = DeviceFrame { triggers: Some([0.0; 2]), ..DeviceFrame::default() };
    f.buttons[slot] = b;
    f
}

#[test]
fn a_way_out_lets_the_keys_go_and_an_older_word_is_not_taken() {
    let mut c = holding();
    c.frame(Some("Escape"), None, Place::Menus);
    assert!(!c.held());
    assert_eq!(c.released(), 1);
    c.scripts_say(Some(0));
    c.frame(None, None, Place::Menus);
    assert!(!c.held(), "a word said before the way out");
    c.scripts_say(Some(1));
    c.frame(None, None, Place::Menus);
    assert!(c.held(), "the package asked again after it");
    c.scripts_say(None);
    c.frame(None, None, Place::Menus);
    assert!(!c.held(), "the package let go");
}

#[test]
fn a_screen_that_shuts_the_capture_lets_it_go_for_good() {
    let mut c = holding();
    c.frame(None, Some("a popup is up"), Place::Menus);
    assert!(!c.held() && !c.open());
    assert_eq!(c.released(), 1);
    c.scripts_say(Some(0));
    c.frame(None, Some("a popup is up"), Place::Menus);
    assert_eq!(c.released(), 1, "an older word: no second way out");
    c.frame(None, None, Place::Menus);
    assert!(!c.held() && c.open(), "closed: the keys stay the game's");
    c.scripts_say(Some(1));
    c.frame(None, None, Place::Menus);
    assert!(c.held());
}

#[test]
fn every_change_between_the_menus_and_a_level_lets_the_keys_go() {
    use Place::*;
    let mut c = MenuCapture::default();
    for (n, place) in [Loading, Ride, Pause, Ride, Results, Loading, Menus, Loading, Menus].into_iter().enumerate() {
        let (n, was) = (n as u32, c.place);
        c.scripts_say(Some(n));
        c.frame(None, None, was);
        assert!(c.held(), "a package may hold the keys in {was:?}");
        c.frame(None, None, place);
        assert!(!c.held() && c.open(), "{was:?} to {place:?}");
        let in_ride = matches!(place, Ride | Pause);
        assert_eq!((c.released(), c.in_ride(), c.placements_open()), (n + 1, in_ride, !in_ride));
        c.scripts_say(Some(n));
        c.frame(None, None, place);
        assert!(!c.held(), "a word said before the change");
    }
    let mut c = MenuCapture::default();
    c.frame(None, None, Loading);
    assert_eq!(c.released(), 1);
}

#[test]
fn escape_is_the_games_in_the_frame_it_ends_a_hold_in_a_level() {
    let keyboard = usize::from(KEYBOARD_DEVICE);
    let mut pressed = DeviceFrame::default();
    (pressed.buttons[r::START], pressed.buttons[r::A]) = (PRESS, STILL);
    for (start, passes) in [(KeyboardStart::Level, true), (KeyboardStart::Menus, false)] {
        let mut c = holding();
        let mut space = DeviceFrame::default();
        space.buttons[r::A] = PRESS;
        assert_eq!(c.device_frame(keyboard, space, start).buttons, [REST; BUTTONS]);
        c.frame(Some("Escape"), None, Place::Menus);
        let f = c.device_frame(keyboard, pressed, start);
        assert_eq!(f.buttons[r::START], if passes { PRESS } else { REST }, "{start:?}");
        assert_eq!(f.buttons[r::A], REST, "{start:?}");
    }
    let mut c = holding();
    c.frame(Some("a pad's Start"), None, Place::Menus);
    assert_eq!(c.device_frame(0, pad(r::START, PRESS), KeyboardStart::Level).buttons[r::START], PRESS);
}

#[test]
fn the_reader_polls_no_captured_press_and_loses_no_release() {
    let polled = |r: &mut PadReader, f: DeviceFrame, device: usize| {
        r.set_frame(device, f);
        r.frame(1.0 / 30.0, 1.0 / 30.0);
        r.poll([true; DEVICES])[device].buttons
    };
    let (mut c, mut rd) = (holding(), PadReader::default());
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::A, PRESS), KeyboardStart::Menus), 0)[r::A], 0.0);
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::A, STILL), KeyboardStart::Menus), 0)[r::A], 0.0);
    c.scripts_say(None);
    c.frame(None, None, Place::Menus);
    assert_eq!(
        polled(&mut rd, c.device_frame(0, pad(r::A, STILL), KeyboardStart::Menus), 0)[r::A],
        0.0,
        "still held after: at rest"
    );
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::A, UP), KeyboardStart::Menus), 0)[r::A], 0.0);
    assert_eq!(
        polled(&mut rd, c.device_frame(0, pad(r::A, PRESS), KeyboardStart::Menus), 0)[r::A],
        1.0,
        "the next press is the game's"
    );

    let (mut c, mut rd) = (MenuCapture::default(), PadReader::default());
    c.frame(None, None, Place::Menus);
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::B, PRESS), KeyboardStart::Menus), 0)[r::B], 1.0);
    c.scripts_say(Some(0));
    c.frame(None, None, Place::Menus);
    assert_eq!(
        polled(&mut rd, c.device_frame(0, pad(r::B, STILL), KeyboardStart::Menus), 0)[r::B],
        0.0,
        "the game's release"
    );
    c.frame(Some("Escape"), None, Place::Menus);
    assert_eq!(
        polled(&mut rd, c.device_frame(0, pad(r::B, STILL), KeyboardStart::Menus), 0)[r::B],
        0.0,
        "no press it did not get"
    );
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::B, REST), KeyboardStart::Menus), 0)[r::B], 0.0);
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::B, PRESS), KeyboardStart::Menus), 0)[r::B], 1.0);

    let (mut c, mut rd) = (holding(), PadReader::default());
    assert_eq!(polled(&mut rd, c.device_frame(0, pad(r::START, PRESS), KeyboardStart::Menus), 0)[r::START], 1.0);
    let keyboard = usize::from(KEYBOARD_DEVICE);
    let mut enter = DeviceFrame::default();
    enter.buttons[r::START] = PRESS;
    assert_eq!(polled(&mut rd, c.device_frame(keyboard, enter, KeyboardStart::Menus), keyboard)[r::START], 0.0);
    let mut c = holding();
    c.device_frame(0, pad(r::X, PRESS), KeyboardStart::Menus);
    c.frame(Some("a pad's Start"), None, Place::Menus);
    let f =
        c.device_frame(0, pad(r::X, ButtonFrame { held: true, pressed: true, released: true }), KeyboardStart::Menus);
    assert_eq!(f.buttons[r::X], PRESS);
}

#[test]
fn the_sticks_and_triggers_rest_until_they_are_let_go() {
    let analog = |l: [f32; 2], r: [f32; 2], t: [f32; 2]| DeviceFrame {
        triggers: Some(t),
        sticks: [l[0], l[1], r[0], r[1]],
        ..DeviceFrame::default()
    };
    let mut c = holding();
    let f = c.device_frame(1, analog([0.9, 0.0], [0.1, 0.1], [1.0, 0.2]), KeyboardStart::Menus);
    assert_eq!((f.sticks, f.triggers), ([0.0; 4], Some([0.0; 2])));
    c.scripts_say(None);
    c.frame(None, None, Place::Menus);
    let f = c.device_frame(1, analog([0.5, 0.0], [0.1, 0.1], [0.6, 0.2]), KeyboardStart::Menus);
    assert_eq!(f.sticks, [0.0, 0.0, 0.1, 0.1], "the left stick past ±0.28 stays at rest; the right one is at rest");
    assert_eq!(f.triggers, Some([0.0, 0.2]));
    let f = c.device_frame(1, analog([0.28, -0.2], [0.1, 0.1], [0.49, 0.2]), KeyboardStart::Menus);
    assert_eq!((f.sticks[0], f.sticks[1], f.triggers), (0.28, -0.2, Some([0.49, 0.2])));
    let f = c.device_frame(1, analog([0.9, 0.0], [0.0, 0.0], [0.9, 0.0]), KeyboardStart::Menus);
    assert_eq!((f.sticks[0], f.triggers), (0.9, Some([0.9, 0.0])), "the next push is the game's");
    let mut c = holding();
    let keyboard = usize::from(KEYBOARD_DEVICE);
    let wasd = DeviceFrame { sticks: [0.0, 1.0, 0.0, 0.0], ..DeviceFrame::default() };
    assert_eq!(c.device_frame(keyboard, wasd, KeyboardStart::Menus).sticks, [0.0; 4]);
}

#[test]
fn the_pointer_buttons_are_kept_from_the_screens_while_held() {
    let mut c = holding();
    assert!(!c.pointer_button(0, true));
    c.scripts_say(None);
    c.frame(None, None, Place::Menus);
    assert!(!c.pointer_button(0, false), "the release of a press the UI never had");
    assert!(c.pointer_button(0, true) && c.pointer_button(0, false));
    let mut c = MenuCapture::default();
    c.frame(None, None, Place::Menus);
    assert!(c.pointer_button(1, true));
    c.keep_pointer_button(1);
    assert!(!c.pointer_button(1, false), "let go for the UI when the capture began");
    assert!(c.pointer_button(1, true));
    assert!(c.pointer_button(7, true), "no such button: the UI's own rule");
}
