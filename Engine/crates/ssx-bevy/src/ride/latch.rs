use std::time::Duration;

use bevy::input::gamepad::{Gamepad, GamepadButton};
use bevy::prelude::{ButtonInput, Entity, KeyCode};
use bevy::time::{Fixed, Time, Virtual};

use super::controls::PadRead;

pub(super) const KEYS: [KeyCode; 31] = [
    KeyCode::ArrowUp,
    KeyCode::ArrowDown,
    KeyCode::ArrowLeft,
    KeyCode::ArrowRight,
    KeyCode::KeyW,
    KeyCode::KeyA,
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::Space,
    KeyCode::Enter,
    KeyCode::AltLeft,
    KeyCode::AltRight,
    KeyCode::Backspace,
    KeyCode::KeyC,
    KeyCode::Numpad8,
    KeyCode::Numpad4,
    KeyCode::Numpad6,
    KeyCode::Numpad2,
    KeyCode::Numpad5,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyQ,
    KeyCode::KeyE,
    KeyCode::KeyZ,
    KeyCode::KeyX,
    KeyCode::ShiftLeft,
    KeyCode::ShiftRight,
    KeyCode::ControlLeft,
    KeyCode::ControlRight,
];

pub(super) const BUTTONS: [GamepadButton; 14] = [
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::North,
    GamepadButton::West,
    GamepadButton::LeftTrigger,
    GamepadButton::RightTrigger,
    GamepadButton::LeftTrigger2,
    GamepadButton::RightTrigger2,
    GamepadButton::Select,
    GamepadButton::RightThumb,
    GamepadButton::DPadUp,
    GamepadButton::DPadDown,
    GamepadButton::DPadLeft,
    GamepadButton::DPadRight,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FrameSpan {
    pub start: Duration,
    pub end: Duration,
    pub step: Duration,
}

impl FrameSpan {
    fn longer_than_a_step(self) -> bool {
        self.end.saturating_sub(self.start) > self.step
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Poll {
    read: bool,
    now: bool,
    seen: bool,
    since: Duration,
    next: bool,
    due: u8,
}

impl Poll {
    fn at(state: bool, at: Duration) -> Self {
        Poll { read: state, now: state, seen: true, since: at, next: state, due: 0 }
    }

    fn observe(&mut self, now: bool, pressed: bool, released: bool, span: FrameSpan) {
        let start = self.now;
        let flips: u8 = match (start != now, pressed && released) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        };
        if flips == 0 {
            self.due = 0;
            return;
        }
        let ended = !self.seen && span.end.saturating_sub(self.since) > span.step;
        let inside = if span.longer_than_a_step() { flips - 1 } else { 0 };
        (self.next, self.due) = if ended { (start, 1 + inside) } else { (!start, inside) };
        (self.now, self.seen, self.since) = (now, false, span.start);
    }

    fn changed(&mut self, now: bool, span: FrameSpan) {
        if now != self.now {
            (self.now, self.seen, self.since) = (now, false, span.start);
        }
    }

    fn step(&mut self) -> bool {
        if self.due > 0 && self.next == self.read {
            (self.next, self.due) = (!self.next, self.due - 1);
        }
        if self.due > 0 {
            (self.read, self.next, self.due) = (self.next, !self.next, self.due - 1);
        } else {
            (self.read, self.seen) = (self.now, true);
        }
        self.read
    }
}

impl Default for Poll {
    fn default() -> Self {
        Poll::at(false, Duration::ZERO)
    }
}

type PadPolls = [Poll; BUTTONS.len()];

fn button_index(b: GamepadButton) -> Option<usize> {
    BUTTONS.iter().position(|&x| x == b)
}

pub(super) fn frame_span(virt: &Time<Virtual>, fixed: &Time<Fixed>) -> FrameSpan {
    let end = virt.elapsed();
    FrameSpan { start: end.saturating_sub(virt.delta()), end, step: fixed.timestep() }
}

// PORT(choice): a step reads of each ride key and pad button a state the button had while its frame's input came in:
// the state the frame left, after the frame's states that no step has read and that may have lasted a whole step (the
// state the frame ended, begun more than a step before the frame's end; the states inside a frame longer than a
// step), one per step; a state that ended before the step's frame is not read later. The console has no events: each
// 30 Hz step polls the pads once (`XamInputGetState` through 0x8317ACD8, 0x82BD6CF0 at 0x823D2FE8 in
// `FSGameSimulationBE_Step`) on its own thread at a period of wall time (0x83047120, 0x83046C48; at most one catch-up
// step, 0x83046CE8) and takes the edges against the last poll (0x82BD6F50), so it sees the state at the poll's moment:
// a press of a step or longer always, a shorter one when the poll falls in it, a turbo at the poll's beat. The port's
// input comes once a drawn frame (Bevy 0.20's key and pad events carry no time) and its steps run in bursts at the
// frames' starts, so a step's poll moment is only known to lie in its frame. The sticks and the triggers' travel are
// read as the frame left them (the step takes the newest value, as a poll does).
#[derive(Debug, Default)]
pub(super) struct PadLatch {
    keys: [Poll; KEYS.len()],
    pads: Vec<(Entity, PadPolls)>,
    view: ButtonInput<KeyCode>,
    span: FrameSpan,
}

impl PadLatch {
    pub fn frame<'a>(
        &mut self,
        keys: &ButtonInput<KeyCode>,
        pads: impl Iterator<Item = (Entity, &'a Gamepad)>,
        span: FrameSpan,
    ) {
        self.span = span;
        for (p, &k) in self.keys.iter_mut().zip(&KEYS) {
            p.observe(keys.pressed(k), keys.just_pressed(k), keys.just_released(k), span);
        }
        self.sync_pads(pads, |p, pad, b| p.observe(pad.pressed(b), pad.just_pressed(b), pad.just_released(b), span));
    }

    pub fn step<'a>(&mut self, keys: &ButtonInput<KeyCode>, pads: impl Iterator<Item = (Entity, &'a Gamepad)>) {
        let span = self.span;
        self.view.release_all();
        for k in keys.get_pressed() {
            self.view.press(*k);
        }
        for (p, &k) in self.keys.iter_mut().zip(&KEYS) {
            p.changed(keys.pressed(k), span);
            if p.step() {
                self.view.press(k);
            } else {
                self.view.release(k);
            }
        }
        self.view.clear();
        self.sync_pads(pads, |p, pad, b| {
            p.changed(pad.pressed(b), span);
            p.step();
        });
    }

    pub fn flush<'a>(&mut self, keys: &ButtonInput<KeyCode>, pads: impl Iterator<Item = (Entity, &'a Gamepad)>) {
        let at = self.span.end;
        for (p, &k) in self.keys.iter_mut().zip(&KEYS) {
            *p = Poll::at(keys.pressed(k), at);
        }
        self.sync_pads(pads, |p, pad, b| *p = Poll::at(pad.pressed(b), at));
    }

    fn sync_pads<'a>(
        &mut self,
        pads: impl Iterator<Item = (Entity, &'a Gamepad)>,
        mut look: impl FnMut(&mut Poll, &Gamepad, GamepadButton),
    ) {
        let (mut kept, at) = (0, self.span.start);
        for (entity, pad) in pads {
            let i = match self.pads.iter().position(|(e, _)| *e == entity) {
                Some(i) => i,
                None => {
                    let mut polls = PadPolls::default();
                    for (p, &b) in polls.iter_mut().zip(&BUTTONS) {
                        *p = Poll::at(pad.pressed(b), at);
                    }
                    self.pads.push((entity, polls));
                    self.pads.len() - 1
                }
            };
            self.pads.swap(kept, i);
            for (p, &b) in self.pads[kept].1.iter_mut().zip(&BUTTONS) {
                look(p, pad, b);
            }
            kept += 1;
        }
        self.pads.truncate(kept);
    }

    pub fn keys(&self) -> &ButtonInput<KeyCode> {
        &self.view
    }

    pub fn pad<'a>(&'a self, entity: Entity, pad: &'a Gamepad) -> StepPad<'a> {
        StepPad { pad, buttons: self.pads.iter().find(|(e, _)| *e == entity).map(|(_, p)| p) }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct StepPad<'a> {
    pad: &'a Gamepad,
    buttons: Option<&'a PadPolls>,
}

impl PadRead for StepPad<'_> {
    fn pressed(&self, button: GamepadButton) -> bool {
        match (self.buttons, button_index(button)) {
            (Some(p), Some(i)) => p[i].read,
            _ => self.pad.pressed(button),
        }
    }

    fn value(&self, button: GamepadButton) -> f32 {
        self.pad.get(button).unwrap_or(0.0)
    }

    fn left_stick(&self) -> bevy::math::Vec2 {
        self.pad.left_stick()
    }

    fn right_stick(&self) -> bevy::math::Vec2 {
        self.pad.right_stick()
    }
}

#[cfg(test)]
mod tests;
