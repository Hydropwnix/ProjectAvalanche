use bevy::input::gamepad::{Gamepad, GamepadButton};
use bevy::prelude::{ButtonInput, Entity, KeyCode};
use bevy::time::{Fixed, Time, Virtual};

use super::controls::PadRead;
pub(super) use ssx_ui::game::input::poll::FrameSpan;
use ssx_ui::game::input::poll::Poll;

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

type PadPolls = [Poll; BUTTONS.len()];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Keep {
    own: bool,
    kept: bool,
}

impl Keep {
    fn turn(&mut self, on: bool, held: bool, pressed: bool) {
        *self = if on {
            Keep { own: held && !pressed && !self.kept, kept: false }
        } else {
            Keep { own: false, kept: held && !pressed && !self.own }
        };
    }

    fn look(&mut self, held: bool, released: bool) {
        if !held || released {
            *self = Keep::default();
        }
    }
}

fn observe(p: &mut Poll, k: &mut Keep, (held, pressed, released): (bool, bool, bool), span: FrameSpan) {
    let was = k.kept;
    k.look(held, released);
    if k.kept {
        p.observe(false, false, false, span);
    } else if was {
        p.observe(held, pressed, pressed && !held, span);
    } else {
        p.observe(held, pressed, released, span);
    }
}

fn button_index(b: GamepadButton) -> Option<usize> {
    BUTTONS.iter().position(|&x| x == b)
}

pub(super) fn frame_span(virt: &Time<Virtual>, fixed: &Time<Fixed>) -> FrameSpan {
    let end = virt.elapsed();
    FrameSpan { start: end.saturating_sub(virt.delta()), end, step: fixed.timestep() }
}

// PORT(choice): a step reads every ride key and pad button by the poll rule of the UI's FE updates
// (`ssx_ui::game::input::poll::Poll`: a state the button had while its frame's input came in, the states of the frame
// that may have lasted a whole step first, one per step), and the sticks and the triggers' travel as the frame left
// them (the step takes the newest value, as a poll does). The console's step polls the pads once (`XamInputGetState`
// through 0x8317ACD8, 0x82BD6CF0 at 0x823D2FE8 in `FSGameSimulationBE_Step`) at a period of wall time (0x83047120,
// 0x83046C48) and takes the edges against the last poll (0x82BD6F50); the port's input comes once a drawn frame and
// its steps run in bursts at the frames' starts.
#[derive(Debug, Default)]
pub(super) struct PadLatch {
    keys: [Poll; KEYS.len()],
    pads: Vec<(Entity, PadPolls, [Keep; BUTTONS.len()])>,
    kept: [Keep; KEYS.len()],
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
        for ((p, kept), &k) in self.keys.iter_mut().zip(&mut self.kept).zip(&KEYS) {
            observe(p, kept, (keys.pressed(k), keys.just_pressed(k), keys.just_released(k)), span);
        }
        self.sync_pads(pads, |p, kept, pad, b| {
            observe(p, kept, (pad.pressed(b), pad.just_pressed(b), pad.just_released(b)), span);
        });
    }

    pub fn keep<'a>(
        &mut self,
        on: bool,
        keys: &ButtonInput<KeyCode>,
        pads: impl Iterator<Item = (Entity, &'a Gamepad)>,
    ) {
        for (kept, &k) in self.kept.iter_mut().zip(&KEYS) {
            kept.turn(on, keys.pressed(k), keys.just_pressed(k));
        }
        self.sync_pads(pads, |_, kept, pad, b| kept.turn(on, pad.pressed(b), pad.just_pressed(b)));
    }

    pub fn step<'a>(&mut self, keys: &ButtonInput<KeyCode>, pads: impl Iterator<Item = (Entity, &'a Gamepad)>) {
        let span = self.span;
        self.view.release_all();
        for k in keys.get_pressed() {
            self.view.press(*k);
        }
        for ((p, kept), &k) in self.keys.iter_mut().zip(&mut self.kept).zip(&KEYS) {
            kept.look(keys.pressed(k), false);
            p.changed(keys.pressed(k) && !kept.kept, span);
            if p.step() {
                self.view.press(k);
            } else {
                self.view.release(k);
            }
        }
        self.view.clear();
        self.sync_pads(pads, |p, kept, pad, b| {
            kept.look(pad.pressed(b), false);
            p.changed(pad.pressed(b) && !kept.kept, span);
            p.step();
        });
    }

    pub fn flush<'a>(&mut self, keys: &ButtonInput<KeyCode>, pads: impl Iterator<Item = (Entity, &'a Gamepad)>) {
        let at = self.span.end;
        for ((p, kept), &k) in self.keys.iter_mut().zip(&mut self.kept).zip(&KEYS) {
            kept.look(keys.pressed(k), keys.just_released(k));
            *p = Poll::at(keys.pressed(k) && !kept.kept, at);
        }
        self.sync_pads(pads, |p, kept, pad, b| {
            kept.look(pad.pressed(b), pad.just_released(b));
            *p = Poll::at(pad.pressed(b) && !kept.kept, at);
        });
    }

    fn sync_pads<'a>(
        &mut self,
        pads: impl Iterator<Item = (Entity, &'a Gamepad)>,
        mut look: impl FnMut(&mut Poll, &mut Keep, &Gamepad, GamepadButton),
    ) {
        let (mut kept, at) = (0, self.span.start);
        for (entity, pad) in pads {
            let i = match self.pads.iter().position(|(e, ..)| *e == entity) {
                Some(i) => i,
                None => {
                    let mut polls = PadPolls::default();
                    for (p, &b) in polls.iter_mut().zip(&BUTTONS) {
                        *p = Poll::at(pad.pressed(b), at);
                    }
                    self.pads.push((entity, polls, Default::default()));
                    self.pads.len() - 1
                }
            };
            self.pads.swap(kept, i);
            let (_, polls, keeps) = &mut self.pads[kept];
            for ((p, k), &b) in polls.iter_mut().zip(keeps).zip(&BUTTONS) {
                look(p, k, pad, b);
            }
            kept += 1;
        }
        self.pads.truncate(kept);
    }

    pub fn keys(&self) -> &ButtonInput<KeyCode> {
        &self.view
    }

    pub fn pad<'a>(&'a self, entity: Entity, pad: &'a Gamepad) -> StepPad<'a> {
        StepPad { pad, buttons: self.pads.iter().find(|(e, ..)| *e == entity).map(|(_, p, k)| (p, k)) }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct StepPad<'a> {
    pad: &'a Gamepad,
    buttons: Option<(&'a PadPolls, &'a [Keep; BUTTONS.len()])>,
}

impl PadRead for StepPad<'_> {
    fn pressed(&self, button: GamepadButton) -> bool {
        match (self.buttons, button_index(button)) {
            (Some((p, _)), Some(i)) => p[i].read(),
            _ => self.pad.pressed(button),
        }
    }

    fn value(&self, button: GamepadButton) -> f32 {
        match (self.buttons, button_index(button)) {
            (Some((_, k)), Some(i)) if k[i].kept => 0.0,
            _ => self.pad.get(button).unwrap_or(0.0),
        }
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
