use super::*;
use crate::game::input::reader;

fn polled(buttons: &[usize], stick: [f32; 2]) -> [PadValues; DEVICES] {
    let mut p = [PadValues { connected: true, ..PadValues::default() }; DEVICES];
    for &b in buttons {
        p[0].buttons[b] = 1.0;
    }
    (p[0].sticks[0], p[0].sticks[1]) = (stick[0], stick[1]);
    p
}

fn begun() -> FrontEndPads {
    let mut p = FrontEndPads::default();
    p.step(&polled(&[], [0.0; 2]), None, Holds::default(), 0);
    p
}

fn reads(p: &mut FrontEndPads, from: u32, inputs: &[&[usize]]) -> Vec<bool> {
    let mut t = from * 33;
    inputs
        .iter()
        .map(|b| {
            t += 33;
            p.step(&polled(b, [0.0; 2]), None, Holds::default(), t).reader_on
        })
        .collect()
}

#[test]
fn a_b_x_or_y_turns_the_reader_off_for_three_updates() {
    for b in [reader::A, reader::B, reader::X, reader::Y] {
        let mut p = begun();
        let on = reads(&mut p, 1, &[&[b], &[b], &[b], &[b], &[b], &[]]);
        assert_eq!(on, [true, false, false, false, true, true], "button {b}");
    }
    for b in [reader::DPAD_DOWN, reader::START, reader::LEFT_SHOULDER] {
        let mut p = begun();
        assert_eq!(reads(&mut p, 1, &[&[b], &[], &[b]]), [true, true, true], "button {b}");
    }
}

#[test]
fn a_press_inside_the_gate_is_not_seen() {
    let mut p = begun();
    let a = reader::A;
    let on = reads(&mut p, 1, &[&[a], &[], &[reader::B], &[reader::B], &[reader::B], &[reader::B]]);
    assert_eq!(on, [true, false, false, false, true, true]);
    assert_eq!(p.records.records[0].pressed, 0, "B was pressed in the gate");
    assert_eq!(p.countdown, 0);
}

#[test]
fn a_pad_pressing_through_the_gate_keeps_the_reader_off() {
    let mut p = begun();
    let (a, b, x, y) = (reader::A, reader::B, reader::X, reader::Y);
    let on = reads(&mut p, 1, &[&[a], &[b], &[x], &[y], &[y], &[y], &[]]);
    assert_eq!(on, [true, false, false, false, false, true, true]);
    let mut p = begun();
    let on = reads(&mut p, 1, &[&[a], &[b], &[b], &[y], &[y], &[]]);
    assert_eq!(on, [true, false, false, false, true, true]);
}

#[test]
fn a_held_word_repeats_after_250_ms() {
    let mut r = PadRecords::default();
    let down = polled(&[reader::DPAD_DOWN], [0.0; 2]);
    let at = |r: &mut PadRecords, t: u32, v: &[PadValues; DEVICES]| {
        fill(&mut r.records, v, None);
        edges(&mut r.records, &mut r.prev, t);
        (r.records[0].pressed, r.records[0].repeat)
    };
    at(&mut r, 1000, &polled(&[], [0.0; 2]));
    assert_eq!(at(&mut r, 1033, &down), (0x8, 0x8), "the press is a repeat too");
    for t in [1066, 1133, 1233, 1283] {
        assert_eq!(at(&mut r, t, &down), (0, 0), "{t} ms");
    }
    assert_eq!(at(&mut r, 1284, &down), (0, 0x8), "251 ms after the press");
    assert_eq!(at(&mut r, 1534, &down), (0, 0), "250 ms after the repeat: not more");
    assert_eq!(at(&mut r, 1535, &down), (0, 0x8));
    assert_eq!(at(&mut r, 1568, &polled(&[], [0.0; 2])), (0, 0), "released");
}

#[test]
fn the_globe_or_the_queue_holds_the_reader_off() {
    for holds in [Holds { globe_busy: true, ..Holds::default() }, Holds { queue_plays: true, ..Holds::default() }] {
        let mut p = begun();
        let out = p.step(&polled(&[reader::DPAD_LEFT], [0.8, 0.0]), None, holds, 100);
        assert!(!out.reader_on);
        assert_eq!(p.records.records[0], Record::default(), "zeroed: the globe reads nothing");
        assert_eq!(p.countdown, -1);
        assert!(p.step(&polled(&[], [0.0; 2]), None, Holds::default(), 133).reader_on);
    }
}

#[test]
fn a_or_start_under_a_movie_skips_it_and_gates_the_reader() {
    let movie = Holds { movie: true, ..Holds::default() };
    for (b, pressed) in [(reader::A, 0x10), (reader::START, 0x8000)] {
        let mut p = begun();
        let out = p.step(&polled(&[b], [0.0; 2]), None, movie, 100);
        assert_eq!(out, StepOut { reader_on: false, skips: vec![pressed], clear_pads: true }, "button {b}");
        assert_eq!(p.countdown, GATE_UPDATES);
        assert_eq!(p.records.records[0], Record::default());
    }
    let mut p = begun();
    let out = p.step(&polled(&[reader::B], [0.0; 2]), None, movie, 100);
    assert_eq!(out, StepOut { reader_on: false, skips: vec![], clear_pads: true }, "B: no skip");
    assert_eq!(p.countdown, GATE_UPDATES, "but the gate");
}

#[test]
fn the_startup_state_skips_on_a_or_start_without_a_gate() {
    let mut r = PadRecords::default();
    r.startup_step(&polled(&[], [0.0; 2]), None, true, 0);
    let out = r.startup_step(&polled(&[reader::START], [0.0; 2]), None, true, 33);
    assert_eq!(out.skips, [0x8000]);
    assert!(!out.clear_pads);
    assert!(r.startup_step(&polled(&[reader::START, reader::B], [0.0; 2]), None, true, 66).skips.is_empty(), "held");
    assert!(r.startup_step(&polled(&[reader::A], [0.0; 2]), None, false, 99).skips.is_empty(), "no movie");
}

#[test]
fn after_the_sign_in_the_records_read_the_players_pad_and_the_keyboard() {
    let mut p = begun();
    let mut v = polled(&[], [0.0; 2]);
    v[1].buttons[reader::A] = 1.0;
    assert!(p.step(&v, Some(0), Holds::default(), 100).reader_on);
    assert!(p.step(&polled(&[], [0.0; 2]), Some(0), Holds::default(), 133).reader_on, "pad 1's A is not read");
    let mut v = polled(&[], [0.0; 2]);
    v[usize::from(crate::game::input::KEYBOARD_DEVICE)].buttons[reader::X] = 1.0;
    p.step(&v, Some(0), Holds::default(), 166);
    assert_eq!(p.countdown, GATE_UPDATES, "the keyboard's X gates");
}

#[test]
fn the_globe_reads_the_records_sticks_and_d_pad_presses() {
    let mut p = begun();
    let mut v = polled(&[reader::DPAD_RIGHT], [0.5, -2.0]);
    v[2].sticks = [0.25, 0.5, 0.0, 0.0];
    p.step(&v, None, Holds::default(), 100);
    assert_eq!(p.globe_input(), (0.75, -0.5, 1.0));
    p.step(&v, None, Holds::default(), 133);
    assert_eq!(p.globe_input(), (0.75, -0.5, 0.0), "held: one step per press");
    p.step(&polled(&[reader::A, reader::DPAD_LEFT], [0.5, 0.0]), None, Holds::default(), 166);
    assert_eq!(p.globe_input(), (0.5, 0.0, -1.0));
    p.step(&polled(&[reader::A], [0.5, 0.0]), None, Holds::default(), 199);
    assert_eq!(p.globe_input(), (0.0, 0.0, 0.0), "the gate's update: the records zeroed");
}

#[test]
fn a_records_held_word_has_the_buttons_and_the_sticks_directions() {
    let mut r = Record::default();
    let mut v = PadValues { connected: true, sticks: [-0.3, 0.29, 0.28, -0.9], ..PadValues::default() };
    v.buttons[reader::A] = 1.0;
    v.buttons[reader::RIGHT_TRIGGER] = 0.5;
    v.buttons[reader::LEFT_TRIGGER] = 0.51;
    r.fill(&v);
    assert_eq!(r.held, 0x10 | 0x200 | 0x10000 | 0x40000 | 0x800000);
    r.fill(&PadValues::default());
    assert_eq!((r.held, r.connected), (0x10 | 0x200 | 0x10000 | 0x40000 | 0x800000, false));
}

#[test]
fn the_front_ends_begin_clears_its_gate_and_its_end_turns_the_reader_on() {
    let mut p = begun();
    p.step(&polled(&[reader::A], [0.0; 2]), None, Holds::default(), 100);
    let mut on = false;
    switch_pads(FrameState::FrontEnd, FrameState::Loading, &mut on, &mut p);
    assert!(on, "the reader on when the state is left");
    assert_eq!(p.countdown, GATE_UPDATES, "the countdown waits for the next begin");
    switch_pads(FrameState::Loading, FrameState::FrontEnd, &mut on, &mut p);
    assert_eq!(p, FrontEndPads::default());
    let out = p.step(&polled(&[reader::A], [0.0; 2]), None, Holds::default(), 133);
    assert!(out.reader_on);
    assert_eq!((p.countdown, p.records.records[0].pressed), (0, 0), "held at the begin: no press");
    let mut off = false;
    switch_pads(FrameState::Startup, FrameState::FrontEnd, &mut off, &mut p);
    assert!(!off, "entering touches no reader");
}

fn with_env<R>(fe: &mut FrontEnd, f: impl FnOnce(&mut FrontEnd, &mut super::super::FeEnv) -> R) -> R {
    let mut values = crate::game::values::UiValues::new();
    let mut loc = crate::game::loc::Localization::empty(crate::game::loc::Language::English);
    let mut cache = crate::game::liveevents::cache::EventCache::default();
    let mut nav = Vec::new();
    let mut ridernet = crate::game::ridernet::NoRiderNet::default();
    let mut env = super::super::FeEnv {
        values: &mut values,
        loc: &mut loc,
        nav_events: &mut nav,
        nav_idle: true,
        ridernet: &mut ridernet,
        live_events: (&mut cache, 0),
        geocache: &crate::game::geocache::GeoCache::new(0),
    };
    f(fe, &mut env)
}

fn level() -> FrontEnd {
    let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    fe.switch_frame_state(FrameState::Level);
    fe
}

#[test]
fn the_levels_records_take_start_only_past_its_loading_branch() {
    let mut fe = level();
    assert!(fe.be_loading, "the init sets +0x21");
    step(&mut fe, &polled(&[], [0.0; 2]));
    step(&mut fe, &polled(&[reader::START], [0.0; 2]));
    assert!(!fe.level_pads.start_pressed(), "the loading branch's polls are its own");
    with_env(&mut fe, hud_ready);
    assert!(!fe.be_loading);
    step(&mut fe, &polled(&[reader::START], [0.0; 2]));
    assert!(!fe.level_pads.start_pressed(), "the first poll copies without edges");
    step(&mut fe, &polled(&[], [0.0; 2]));
    step(&mut fe, &polled(&[reader::START], [0.0; 2]));
    assert!(fe.level_pads.start_pressed());
    fe.switch_frame_state(FrameState::Loading);
    fe.switch_frame_state(FrameState::Level);
    assert!(fe.be_loading && !fe.level_pads.start_pressed(), "every entry is the init's");
}

#[test]
fn each_state_runs_the_online_parts_in_its_places() {
    let mut fe = level();
    let places = |fe: &FrontEnd| (fe.online_manager_first(), fe.online_manager_after(), fe.cache_ticks());
    assert_eq!(places(&fe), (false, true, false), "the level loading");
    with_env(&mut fe, hud_ready);
    assert_eq!(places(&fe), (true, false, false), "the level");
    fe.switch_frame_state(FrameState::Loading);
    assert_eq!(places(&fe), (false, false, true), "the loading state");
    fe.switch_frame_state(FrameState::FrontEnd);
    assert_eq!(places(&fe), (true, false, true), "the front end");
    fe.switch_frame_state(FrameState::Startup);
    assert_eq!(places(&fe), (true, false, true), "the startup");
}

#[test]
fn the_tutorial_manager_and_starts_pause_run_in_the_levels_ride_frame() {
    let mut fe = level();
    fe.tutorial_ui = true;
    fe.tutorial_pause.input_choice = true;
    fe.screen = crate::game::fe::screens::id::HUD;
    step(&mut fe, &polled(&[], [0.0; 2]));
    step(&mut fe, &polled(&[reader::START], [0.0; 2]));
    with_env(&mut fe, |fe, env| fe.ride_frame_input(env));
    assert!(fe.tutorial_pause.input_choice, "not while the level loads");
    assert!(!fe.log.iter().any(|l| l.contains("pause: 0xC3F77F89")));
    with_env(&mut fe, hud_ready);
    step(&mut fe, &polled(&[], [0.0; 2]));
    step(&mut fe, &polled(&[reader::START], [0.0; 2]));
    with_env(&mut fe, |fe, env| fe.ride_frame_input(env));
    assert!(!fe.tutorial_pause.input_choice, "posted");
    let at = |what: &str| fe.log.iter().position(|l| l.contains(what));
    let (choice, pause) = (at("tutorial input choice: message 0xFCCD4EB8 {2}"), at("pause: 0xC3F77F89 {1}"));
    assert!(choice.is_some() && choice < pause, "{:?}", fe.log);

    let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    fe.switch_frame_state(FrameState::FrontEnd);
    fe.tutorial_ui = true;
    fe.tutorial_pause.input_choice = true;
    with_env(&mut fe, |fe, env| fe.ride_frame_input(env));
    assert!(fe.tutorial_pause.input_choice, "the front end's frame has no tutorial manager");
}
