use crate::game::input::reader::{self as r, DEVICES, PadValues};
use crate::game::input::{KEYBOARD_DEVICE, PADS};

use super::super::{FeEnv, FrontEnd};

pub const ITEM: &str = "TXT_AVA_PAUSE_PHOTO";
pub const PAUSE_ACTION: &str = "A_AvaPausePhoto";

// PORT(choice): the photo camera turns about the rider at π/2 rad/s (the left stick's horizontal or the D-pad's left
// and right) and tilts at π/4 rad/s (the left stick's vertical or the D-pad's up and down: up looks from higher) at
// full deflection, moves in or out at 3 m/s (the right stick's vertical, up in; or the bumpers: RB out, LB in) and
// narrows or widens its field of view at 20°/s (the triggers: LT narrower, RT wider); a press of A takes a picture, B
// or START (released) goes back to the menu. Sticks below 0.2 read as centred (Bevy's own gamepad dead zone is 0.05,
// the menus' stick D-pad needs 0.4: 0x82576760); a button is down from 0.5 as the menus' handler reads it. The
// console's pause menu had no camera.
pub const YAW_RATE: f32 = std::f32::consts::FRAC_PI_2;
pub const PITCH_RATE: f32 = std::f32::consts::FRAC_PI_4;
pub const DISTANCE_RATE: f32 = 3.0;
pub const FOV_RATE: f32 = 20.0;
const DEAD_ZONE: f32 = 0.2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moves {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov: f32,
}

impl Moves {
    fn add(&mut self, o: Moves) {
        self.yaw += o.yaw;
        self.pitch += o.pitch;
        self.distance += o.distance;
        self.fov += o.fov;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Photo {
    pub available: bool,
    open: Option<Open>,
}

#[derive(Clone, Copy, Debug)]
struct Open {
    moves: Moves,
    shots: u32,
    a: bool,
    back: bool,
    closing: bool,
}

impl Photo {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn take(&mut self) -> Option<(Moves, u32)> {
        let o = self.open.as_mut()?;
        Some((std::mem::take(&mut o.moves), std::mem::take(&mut o.shots)))
    }
}

pub fn item(fe: &FrontEnd) -> bool {
    fe.ava.hub.on && !fe.network_session && fe.ava.photo.available
}

pub fn action(fe: &mut FrontEnd, _env: &mut FeEnv, action: &str) {
    if action != PAUSE_ACTION || !fe.pause.active || !item(fe) || fe.ava.photo.is_open() {
        return;
    }
    fe.pause.last = Some(PAUSE_ACTION);
    fe.ava.photo.open = Some(Open::new());
    fe.note("pause menu: the photo camera opens");
}

pub fn poll(fe: &mut FrontEnd, polled: &[PadValues; DEVICES], step: f32) {
    if fe.ava.photo.open.is_some() && !fe.pause.active {
        fe.ava.photo.open = None;
        fe.note("photo camera: closed with the pause");
        return;
    }
    let active = fe.pads.active_pad();
    let Some(o) = fe.ava.photo.open.as_mut() else { return };
    let Some((sticks, buttons)) = controls(polled, active) else {
        fe.ava.photo.open = None;
        fe.note("photo camera: closed, the player's pad disconnected");
        return;
    };
    if o.read(sticks, buttons, step) {
        fe.ava.photo.open = None;
        fe.note("photo camera: closed, back to the pause menu");
    }
}

fn controls(polled: &[PadValues; DEVICES], active: Option<usize>) -> Option<([f32; 4], [f32; r::BUTTONS])> {
    if active.is_some_and(|a| !polled.get(a).is_some_and(|v| v.connected)) {
        return None;
    }
    let devices = (0..PADS).filter(|d| active.is_none_or(|a| a == *d)).chain([usize::from(KEYBOARD_DEVICE)]);
    let mut sticks = [0.0_f32; 4];
    let mut buttons = [0.0_f32; r::BUTTONS];
    for v in devices.filter_map(|d| polled.get(d)).filter(|v| v.connected) {
        for (s, x) in sticks.iter_mut().zip(v.sticks) {
            if x.is_finite() && x.abs() > s.abs() {
                *s = x.clamp(-1.0, 1.0);
            }
        }
        for (b, x) in buttons.iter_mut().zip(v.buttons) {
            if x.is_finite() {
                *b = b.max(x.clamp(0.0, 1.0));
            }
        }
    }
    Some((sticks, buttons))
}

impl Open {
    fn new() -> Self {
        Open { moves: Moves::default(), shots: 0, a: true, back: true, closing: false }
    }

    fn read(&mut self, sticks: [f32; 4], buttons: [f32; r::BUTTONS], step: f32) -> bool {
        let stick = |i: usize| if sticks[i].abs() < DEAD_ZONE { 0.0 } else { sticks[i] };
        let down = |b: usize| buttons[b] >= 0.5;
        let pair = |plus: usize, minus: usize| f32::from(u8::from(down(plus))) - f32::from(u8::from(down(minus)));
        let axis = |a: f32, b: f32| (a + b).clamp(-1.0, 1.0);
        self.moves.add(Moves {
            yaw: axis(stick(0), pair(r::DPAD_RIGHT, r::DPAD_LEFT)) * YAW_RATE * step,
            pitch: axis(stick(1), pair(r::DPAD_UP, r::DPAD_DOWN)) * PITCH_RATE * step,
            distance: axis(-stick(3), pair(r::RIGHT_SHOULDER, r::LEFT_SHOULDER)) * DISTANCE_RATE * step,
            fov: (buttons[r::RIGHT_TRIGGER] - buttons[r::LEFT_TRIGGER]) * FOV_RATE * step,
        });
        let a = down(r::A);
        if a && !self.a {
            self.shots = self.shots.saturating_add(1);
        }
        self.a = a;
        let back = down(r::B) || down(r::START);
        self.closing |= back && !self.back;
        self.back = back;
        self.closing && !back
    }
}

#[cfg(test)]
mod tests;
