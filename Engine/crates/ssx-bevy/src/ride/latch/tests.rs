use std::time::Duration;

use bevy::input::ButtonState;
use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent, RawGamepadButtonChangedEvent, RawGamepadEvent};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::ride::controls::live_read;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Read {
    Polled,
    PerFrame,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Device {
    Key,
    Pad,
}

#[derive(Clone, Copy, Debug)]
struct Step {
    frame: usize,
    at: Duration,
    a: bool,
}

#[derive(Resource, Default)]
struct Bench {
    latch: PadLatch,
    frame: usize,
    frame_a: bool,
    steps: Vec<Step>,
}

fn count_frame(mut b: ResMut<Bench>) {
    b.frame += 1;
}

fn frame_read(
    mut b: ResMut<Bench>,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<(Entity, &Gamepad)>,
    (virt, fixed): (Res<Time<Virtual>>, Res<Time<Fixed>>),
) {
    b.latch.frame(&keys, pads.iter(), frame_span(&virt, &fixed));
}

fn polled_step(
    mut b: ResMut<Bench>,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<(Entity, &Gamepad)>,
    fixed: Res<Time<Fixed>>,
) {
    let b = &mut *b;
    b.latch.step(&keys, pads.iter());
    let read = live_read(b.latch.keys(), pads.iter().map(|(e, p)| b.latch.pad(e, p)), true, false, false);
    b.steps.push(Step { frame: b.frame, at: fixed.elapsed(), a: read.input.jump });
}

fn per_frame_read(mut b: ResMut<Bench>, keys: Res<ButtonInput<KeyCode>>, pads: Query<(Entity, &Gamepad)>) {
    b.frame_a = live_read(&keys, pads.iter().map(|(_, p)| p), true, false, false).input.jump;
}

fn per_frame_step(mut b: ResMut<Bench>, fixed: Res<Time<Fixed>>) {
    let step = Step { frame: b.frame, at: fixed.elapsed(), a: b.frame_a };
    b.steps.push(step);
}

fn bench(read: Read) -> (App, Entity, Entity) {
    let mut app = App::new();
    app.add_plugins((bevy::time::TimePlugin, bevy::input::InputPlugin));
    app.insert_resource(Time::<Fixed>::from_hz(f64::from(ssx_physics::SIM_HZ)));
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(10)));
    app.init_resource::<Bench>();
    app.add_systems(RunFixedMainLoop, count_frame.in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop));
    match read {
        Read::Polled => {
            app.add_systems(
                RunFixedMainLoop,
                frame_read.after(count_frame).in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            );
            app.add_systems(FixedUpdate, polled_step);
        }
        Read::PerFrame => {
            app.add_systems(FixedUpdate, per_frame_step);
            app.add_systems(Update, per_frame_read);
        }
    }
    let window = app.world_mut().spawn_empty().id();
    let pad = app.world_mut().spawn_empty().id();
    let connection = GamepadConnection::Connected { name: "test pad".into(), vendor_id: None, product_id: None };
    app.world_mut().write_message(GamepadConnectionEvent::new(pad, connection));
    app.update();
    (app, window, pad)
}

fn send(app: &mut App, device: Device, window: Entity, pad: Entity, down: bool) {
    let world = app.world_mut();
    match device {
        Device::Key => {
            let state = if down { ButtonState::Pressed } else { ButtonState::Released };
            world.write_message(KeyboardInput {
                key_code: KeyCode::Space,
                logical_key: Key::Space,
                state,
                text: None,
                repeat: false,
                window,
            });
        }
        Device::Pad => {
            let value = if down { 1.0 } else { 0.0 };
            let event = RawGamepadButtonChangedEvent::new(pad, GamepadButton::South, value);
            world.write_message(RawGamepadEvent::Button(event));
        }
    }
}

fn drive(
    read: Read,
    device: Device,
    frame_ms: f64,
    events: &[(f64, bool)],
    end_ms: f64,
) -> (Vec<Step>, Vec<(f64, f64)>) {
    let (mut app, window, pad) = bench(read);
    let ms = |w: &World| w.resource::<Time<Virtual>>().elapsed().as_secs_f64() * 1000.0;
    let t0 = ms(app.world());
    {
        let mut b = app.world_mut().resource_mut::<Bench>();
        (b.frame, b.steps) = (0, Vec::new());
    }
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(frame_ms / 1000.0)));
    let (mut spans, mut next) = (Vec::new(), 0);
    while ms(app.world()) - t0 < end_ms {
        let start = ms(app.world()) - t0;
        let end = start + frame_ms;
        while let Some(&(_, down)) = events.get(next).filter(|e| e.0 <= end) {
            send(&mut app, device, window, pad, down);
            next += 1;
        }
        app.update();
        spans.push((start, ms(app.world()) - t0));
    }
    let offset = Duration::from_secs_f64(t0 / 1000.0);
    let steps = app.world().resource::<Bench>().steps.iter().map(|s| Step { at: s.at - offset, ..*s }).collect();
    (steps, spans)
}

const START_MS: f64 = 100.000_137;

fn state_at(events: &[(f64, bool)], t: f64) -> bool {
    events.iter().take_while(|e| e.0 <= t).last().is_some_and(|e| e.1)
}

fn states_in(events: &[(f64, bool)], (a, b): (f64, f64)) -> [bool; 2] {
    let mut had = [false; 2];
    had[usize::from(state_at(events, a))] = true;
    for e in events.iter().filter(|e| a < e.0 && e.0 <= b) {
        had[usize::from(e.1)] = true;
    }
    had
}

fn taps(down_ms: f64, n: u32, gaps: bool) -> Vec<(f64, bool)> {
    let mut events = if gaps { vec![(50.0, true)] } else { Vec::new() };
    for k in 0..n {
        let t = START_MS + f64::from(k) * (300.0 + 1.9);
        events.extend([(t, gaps), (t + down_ms, !gaps)]);
    }
    events
}

fn turbo(hz: f64, start: f64, seconds: f64) -> Vec<(f64, bool)> {
    let half = 500.0 / hz;
    (0..(seconds * hz) as u32)
        .flat_map(|k| [(start + f64::from(k) * 2.0 * half, true), (start + (f64::from(k) * 2.0 + 1.0) * half, false)])
        .collect()
}

fn edges_per_event(steps: &[Step], spans: &[(f64, f64)], events: &[(f64, bool)], pressed: bool) -> Vec<u32> {
    let times: Vec<f64> = events.iter().filter(|e| e.1 == pressed).map(|e| e.0).collect();
    let mut n = vec![0u32; times.len()];
    let mut was = false;
    for s in steps {
        if s.a == pressed && was != pressed {
            let end = spans[s.frame - 1].1;
            if let Some(k) = times.iter().rposition(|&t| t <= end) {
                n[k] += 1;
            }
        }
        was = s.a;
    }
    n
}

const FRAMES_MS: [f64; 7] = [6.944, 16.667, 20.0, 28.0, 33.333, 40.0, 50.0];

#[test]
fn a_press_or_release_a_poll_cannot_miss_reaches_one_step() {
    let mut lost_before = Vec::new();
    for device in [Device::Key, Device::Pad] {
        for frame in FRAMES_MS {
            for d in [34.0, 40.0, 50.0, 70.0, 100.0] {
                for gaps in [false, true] {
                    let ev = taps(d, 40, gaps);
                    let end = ev.last().map_or(0.0, |e| e.0) + 300.0;
                    let (steps, spans) = drive(Read::Polled, device, frame, &ev, end);
                    let n = edges_per_event(&steps, &spans, &ev, !gaps);
                    let bad: Vec<usize> = (0..n.len()).filter(|&k| n[k] != 1).collect();
                    let what = if gaps { "releases" } else { "taps" };
                    assert!(bad.is_empty(), "{device:?}, {frame} ms frames, {d} ms {what}: {bad:?} not once ({n:?})");
                    if device == Device::Key && !gaps {
                        let (steps, spans) = drive(Read::PerFrame, device, frame, &ev, end);
                        let n = edges_per_event(&steps, &spans, &ev, true);
                        lost_before.push((frame, d, n.iter().filter(|&&x| x == 0).count()));
                    }
                }
            }
        }
    }
    for (frame, d, n) in &lost_before {
        ssx_core::println!("v0.4.1: {frame:>6.2} ms frames, {d:>3} ms taps: {n:>2} of 40 lost");
    }
    assert!(lost_before.iter().any(|&(f, d, n)| f == 50.0 && d == 40.0 && n > 0), "{lost_before:?}");
}

fn double_press(d: f64) -> Vec<(f64, bool)> {
    let t = START_MS + 0.37;
    vec![
        (t, true),
        (t + d, false),
        (t + 2.0 * d, true),
        (t + 3.0 * d, false),
        (t + 4.0 * d, true),
        (t + 4.0 * d + 1000.0, false),
    ]
}

#[test]
fn every_read_is_a_state_of_its_frame() {
    for frame in [3.333, 6.944, 16.667, 20.0, 28.0, 33.333, 40.0, 50.0] {
        let mut patterns: Vec<(String, Vec<(f64, bool)>)> = [10.0, 15.0, 20.0, 25.0, 30.0]
            .iter()
            .map(|&hz| (format!("{hz} Hz turbo"), turbo(hz, START_MS + 0.37, 2.0)))
            .collect();
        patterns.extend([10.0, 25.0, 40.0].map(|d| (format!("double press of {d} ms"), double_press(d))));
        for (name, ev) in &patterns {
            let (steps, spans) = drive(Read::Polled, Device::Pad, frame, ev, 2500.0);
            for s in &steps {
                let had = states_in(ev, spans[s.frame - 1]);
                assert!(
                    had[usize::from(s.a)],
                    "{name}, {frame} ms frames: frame {} {:?} read {}",
                    s.frame,
                    spans[s.frame - 1],
                    s.a
                );
            }
        }
    }
}

fn press_edges(steps: &[Step], events: &[(f64, bool)]) -> (usize, usize) {
    let count = |reads: Vec<bool>| reads.windows(2).filter(|w| w[1] && !w[0]).count();
    let polled = count(steps.iter().map(|s| s.a).collect());
    let console = count(steps.iter().map(|s| state_at(events, s.at.as_secs_f64() * 1000.0)).collect());
    (polled, console)
}

#[test]
fn a_turbo_is_read_at_the_polls_beat() {
    for (frame, hz) in [(6.944, 30.0), (3.333, 30.0), (3.333, 25.0), (3.333, 20.0)] {
        let ev = turbo(hz, START_MS + 0.37, 3.0);
        let (steps, spans) = drive(Read::Polled, Device::Pad, frame, &ev, 3300.0);
        for s in &steps {
            let end = state_at(&ev, spans[s.frame - 1].1);
            assert_eq!(s.a, end, "{hz} Hz turbo, {frame} ms frames: frame {} {:?}", s.frame, spans[s.frame - 1]);
        }
    }
    for (frame, hz) in [(6.944, 20.0), (6.944, 25.0), (16.667, 20.0)] {
        let ev = turbo(hz, START_MS + 0.37, 3.0);
        let (steps, _) = drive(Read::Polled, Device::Pad, frame, &ev, 3300.0);
        let (polled, console) = press_edges(&steps, &ev);
        ssx_core::println!("{hz} Hz turbo, {frame} ms frames: {polled} presses read, the poll's {console}");
        assert!(
            polled.abs_diff(console) <= 2,
            "{hz} Hz turbo, {frame} ms frames: {polled} presses, the poll's {console}"
        );
    }
}

#[test]
fn a_held_button_is_one_press() {
    let ev = [(START_MS + 0.37, true), (START_MS + 1000.37, false)];
    for device in [Device::Key, Device::Pad] {
        for frame in [3.333, 6.944, 16.667, 20.0, 28.0, 33.333, 40.0, 50.0] {
            let (steps, spans) = drive(Read::Polled, device, frame, &ev, 1400.0);
            let presses = edges_per_event(&steps, &spans, &ev, true);
            let releases = edges_per_event(&steps, &spans, &ev, false);
            assert_eq!((presses, releases), (vec![1], vec![1]), "{device:?}, {frame} ms frames");
        }
    }
}

fn span(k: u64, ms: u64) -> FrameSpan {
    let at = |t: u64| Duration::from_millis(t);
    FrameSpan { start: at(k * ms), end: at((k + 1) * ms), step: Duration::from_secs_f64(1.0 / 30.0) }
}

fn tap(keys: &mut ButtonInput<KeyCode>, k: KeyCode) {
    keys.clear();
    keys.press(k);
    keys.release(k);
}

#[test]
fn a_step_reads_its_own_frame() {
    let (mut keys, mut latch) = (ButtonInput::<KeyCode>::default(), PadLatch::default());
    let pads = std::iter::empty::<(Entity, &Gamepad)>();
    let k = KeyCode::KeyK;
    for f in 0..10 {
        tap(&mut keys, k);
        latch.frame(&keys, pads.clone(), span(f, 10));
    }
    keys.clear();
    latch.frame(&keys, pads.clone(), span(10, 10));
    latch.step(&keys, pads.clone());
    assert!(!latch.keys().pressed(k), "ten taps in the frames before the step's");
    let long = FrameSpan { start: Duration::from_millis(110), end: Duration::from_millis(160), ..span(0, 10) };
    tap(&mut keys, k);
    latch.frame(&keys, pads.clone(), long);
    latch.step(&keys, pads.clone());
    assert!(latch.keys().pressed(k), "a tap inside a frame of 50 ms");
    latch.step(&keys, pads.clone());
    assert!(!latch.keys().pressed(k), "then the state the frame left");
    tap(&mut keys, k);
    latch.frame(&keys, pads.clone(), span(8, 20));
    latch.step(&keys, pads.clone());
    assert!(!latch.keys().pressed(k), "a tap inside a frame of 20 ms");
    tap(&mut keys, k);
    latch.frame(
        &keys,
        pads.clone(),
        FrameSpan { start: Duration::from_millis(180), end: Duration::from_millis(230), ..long },
    );
    latch.flush(&keys, pads.clone());
    latch.step(&keys, pads.clone());
    assert!(!latch.keys().pressed(k), "flushed");
    keys.press(KeyCode::KeyM);
    latch.step(&keys, pads.clone());
    assert!(latch.keys().pressed(KeyCode::KeyM), "not polled: as held");
}

#[test]
fn a_state_that_may_have_lasted_a_step_is_read() {
    let pads = std::iter::empty::<(Entity, &Gamepad)>();
    let k = KeyCode::Space;
    for (ms, read) in [(20, true), (15, false)] {
        let (mut keys, mut latch) = (ButtonInput::<KeyCode>::default(), PadLatch::default());
        keys.press(k);
        latch.frame(&keys, pads.clone(), span(1, ms));
        keys.clear();
        keys.release(k);
        latch.frame(&keys, pads.clone(), span(2, ms));
        latch.step(&keys, pads.clone());
        assert_eq!(latch.keys().pressed(k), read, "a press over two frames of {ms} ms");
    }
    let (mut keys, mut latch) = (ButtonInput::<KeyCode>::default(), PadLatch::default());
    keys.press(k);
    latch.frame(&keys, pads.clone(), span(0, 50));
    latch.step(&keys, pads.clone());
    keys.clear();
    keys.release(k);
    keys.press(k);
    latch.frame(&keys, pads.clone(), span(1, 50));
    latch.step(&keys, pads.clone());
    assert!(!latch.keys().pressed(k), "the release inside the frame");
    latch.step(&keys, pads.clone());
    assert!(latch.keys().pressed(k), "the press again");
    keys.clear();
    latch.frame(&keys, pads.clone(), span(2, 50));
    latch.step(&keys, pads.clone());
    assert!(latch.keys().pressed(k), "held");
}

#[test]
fn across_a_packages_hold_the_ride_keeps_its_inputs_and_gets_none_of_the_packages() {
    const STEP: Duration = Duration::from_nanos(33_333_333);
    let id = Entity::from_raw_u32(7).unwrap();
    let (mut latch, mut keys, mut pad) = (PadLatch::default(), ButtonInput::<KeyCode>::default(), Gamepad::default());
    let mut n = 0;
    let mut read = |keys: &mut ButtonInput<KeyCode>, pad: &mut Gamepad, hold: Option<bool>| {
        n += 1;
        let span = FrameSpan { start: STEP * (n - 1), end: STEP * n, step: STEP };
        if let Some(on) = hold {
            latch.keep(on, keys, std::iter::once((id, &*pad)));
            latch.flush(keys, std::iter::once((id, &*pad)));
        } else {
            latch.frame(keys, std::iter::once((id, &*pad)), span);
        }
        latch.step(keys, std::iter::once((id, &*pad)));
        let r = live_read(latch.keys(), std::iter::once(latch.pad(id, pad)), true, false, false);
        keys.clear();
        pad.digital_mut().clear();
        (r.input.steer, r.r1, r.input.jump, r.tricks.b, r.rewind, r.l2)
    };
    keys.press(KeyCode::ArrowRight);
    pad.digital_mut().press(GamepadButton::RightTrigger);
    let (steer, r1, ..) = read(&mut keys, &mut pad, None);
    assert!(steer.abs() == 1.0 && r1);
    read(&mut keys, &mut pad, Some(true));
    keys.press(KeyCode::Space);
    keys.press(KeyCode::Backspace);
    for b in [GamepadButton::East, GamepadButton::LeftTrigger2] {
        pad.digital_mut().press(b);
        pad.analog_mut().set(b, 1.0);
    }
    pad.digital_mut().release(GamepadButton::RightTrigger);
    read(&mut keys, &mut pad, None);
    pad.digital_mut().press(GamepadButton::RightTrigger);
    read(&mut keys, &mut pad, None);
    let ended = (steer, false, false, false, false, 0.0);
    assert_eq!(read(&mut keys, &mut pad, Some(false)), ended);
    assert_eq!(read(&mut keys, &mut pad, None), ended);
    keys.release(KeyCode::Backspace);
    keys.release(KeyCode::Space);
    pad.digital_mut().release(GamepadButton::East);
    pad.digital_mut().release(GamepadButton::RightTrigger);
    pad.digital_mut().press(GamepadButton::RightTrigger);
    pad.digital_mut().release(GamepadButton::LeftTrigger2);
    pad.analog_mut().set(GamepadButton::LeftTrigger2, 0.0);
    assert_eq!(read(&mut keys, &mut pad, None), (steer, true, false, false, false, 0.0), "no release is a press");
    keys.press(KeyCode::Backspace);
    pad.digital_mut().press(GamepadButton::LeftTrigger2);
    pad.analog_mut().set(GamepadButton::LeftTrigger2, 1.0);
    assert_eq!(read(&mut keys, &mut pad, None), (steer, true, false, false, true, 1.0));
    keys.release(KeyCode::Backspace);
    read(&mut keys, &mut pad, Some(true));
    keys.press(KeyCode::Backspace);
    assert!(read(&mut keys, &mut pad, Some(false)).4);
}
