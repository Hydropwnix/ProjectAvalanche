use std::collections::{BTreeSet, HashMap};

use bevy::prelude::*;
use ssx_script::host::game::keys::ride_reads;

pub(in crate::script) const LEVEL2_KEYBOARD: &[(KeyCode, &str)] = &[
    (KeyCode::F1, "f1"),
    (KeyCode::Delete, "del"),
    (KeyCode::ArrowUp, "up"),
    (KeyCode::ArrowDown, "down"),
    (KeyCode::ArrowLeft, "left"),
    (KeyCode::ArrowRight, "right"),
    (KeyCode::Enter, "enter"),
    (KeyCode::NumpadEnter, "enter"),
    (KeyCode::Backspace, "bksp"),
    (KeyCode::KeyA, "a"),
    (KeyCode::KeyC, "c"),
    (KeyCode::KeyD, "d"),
    (KeyCode::KeyE, "e"),
    (KeyCode::KeyF, "f"),
    (KeyCode::KeyG, "g"),
    (KeyCode::KeyH, "h"),
    (KeyCode::KeyI, "i"),
    (KeyCode::KeyJ, "j"),
    (KeyCode::KeyK, "k"),
    (KeyCode::KeyL, "l"),
    (KeyCode::KeyN, "n"),
    (KeyCode::KeyQ, "q"),
    (KeyCode::KeyR, "r"),
    (KeyCode::KeyS, "s"),
    (KeyCode::KeyT, "t"),
    (KeyCode::KeyV, "v"),
    (KeyCode::KeyW, "w"),
    (KeyCode::KeyX, "x"),
    (KeyCode::KeyY, "y"),
    (KeyCode::KeyZ, "z"),
    (KeyCode::Space, "space"),
];

pub(in crate::script) const PAD_BUTTONS: &[(GamepadButton, &str)] = &[
    (GamepadButton::DPadUp, "dp_up"),
    (GamepadButton::DPadDown, "dp_down"),
    (GamepadButton::DPadLeft, "dp_left"),
    (GamepadButton::DPadRight, "dp_right"),
    (GamepadButton::South, "pad_a"),
    (GamepadButton::East, "pad_b"),
    (GamepadButton::West, "pad_x"),
    (GamepadButton::North, "pad_y"),
    (GamepadButton::LeftTrigger, "pad_lb"),
    (GamepadButton::RightTrigger, "pad_rb"),
    (GamepadButton::Select, "pad_view"),
    (GamepadButton::Start, "pad_menu"),
    (GamepadButton::LeftThumb, "pad_ls"),
    (GamepadButton::RightThumb, "pad_rs"),
];

pub(in crate::script) const MOUSE_BUTTONS: &[(MouseButton, &str)] =
    &[(MouseButton::Left, "mouse1"), (MouseButton::Right, "mouse2"), (MouseButton::Middle, "mouse3")];

const STICK_KEYS: [&str; 4] = ["dp_down", "dp_up", "dp_left", "dp_right"];

// PORT(choice): at most 16 notches a frame reach the scripts (a press and a release each, 32 of the frame's events);
// the console has no wheel.
const MAX_NOTCHES: u32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct KeyState {
    pub held: bool,
    pub pressed: bool,
    pub released: bool,
}

#[derive(Clone, Copy, Debug)]
struct Key {
    held: bool,
    pressed: bool,
    again: bool,
}

impl Key {
    fn of(sources: impl Iterator<Item = KeyState>) -> Key {
        let (mut held, mut pressed, mut holders_again) = (false, false, true);
        for s in sources {
            held |= s.held;
            pressed |= s.pressed;
            if s.held {
                holders_again &= s.pressed && s.released;
            }
        }
        Key { held, pressed, again: held && holders_again }
    }
}

pub(super) fn stick_dpad(last: [f32; 2], mut cur: [f32; 2]) -> ([bool; 4], [f32; 2]) {
    const T: f64 = 0.4;
    let past = |v: f32| f64::from(v) < -T || f64::from(v) > T;
    let (x, y) = (f64::from(cur[0]), f64::from(cur[1]));
    let (mut down, mut up, mut left, mut right) = (y < -T, y > T, x < -T, x > T);
    let mut vertical = down || up;
    if past(last[1]) && vertical {
        cur[0] = 0.0;
        (left, right) = (false, false);
    }
    if past(last[0]) && vertical {
        cur[1] = 0.0;
        (down, up, vertical) = (false, false, false);
    }
    if vertical {
        cur[0] = 0.0;
        (left, right) = (false, false);
    }
    ([down, up, left, right], cur)
}

fn stick_was(last: [f32; 2]) -> [bool; 4] {
    const T: f64 = 0.4;
    let (x, y) = (f64::from(last[0]), f64::from(last[1]));
    [y < -T, y > T, x < -T, x > T]
}

#[derive(Debug, Default)]
pub(super) struct HeardKeys {
    held: BTreeSet<&'static str>,
    sticks: HashMap<Entity, [f32; 2]>,
    lines: f32,
    pixels: f32,
}

pub(super) type Sink<'a> = dyn FnMut(&'static str, bool) -> bool + 'a;

impl HeardKeys {
    pub(super) fn sticks(&mut self, pads: &[(Entity, Vec2)]) -> Vec<(&'static str, KeyState)> {
        self.sticks.retain(|e, _| pads.iter().any(|(p, _)| p == e));
        let mut out = Vec::new();
        for &(e, v) in pads {
            let last = self.sticks.get(&e).copied().unwrap_or_default();
            let (now, read) = stick_dpad(last, [v.x, v.y]);
            self.sticks.insert(e, read);
            let was = stick_was(last);
            for (k, name) in STICK_KEYS.into_iter().enumerate() {
                out.push((name, KeyState { held: now[k], pressed: now[k] && !was[k], released: !now[k] && was[k] }));
            }
        }
        out
    }

    pub(super) fn step(&mut self, now: &[(&'static str, KeyState)], deaf: bool, riding: bool, out: &mut Sink) {
        if deaf {
            for k in std::mem::take(&mut self.held) {
                out(k, false);
            }
            return;
        }
        let mut names: Vec<&'static str> = Vec::new();
        for &(name, _) in now {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let key = |name: &str| Key::of(now.iter().filter(|(n, _)| *n == name).map(|(_, s)| *s));
        let heard: Vec<&'static str> = self.held.iter().copied().collect();
        for name in heard {
            let k = key(name);
            if !k.held || (riding && ride_reads(name)) {
                self.held.remove(name);
                out(name, false);
            } else if k.again {
                out(name, false);
                if !out(name, true) {
                    self.held.remove(name);
                }
            }
        }
        for name in names {
            let k = key(name);
            if self.held.contains(name) || !k.pressed || (riding && ride_reads(name)) {
                continue;
            }
            if out(name, true) {
                if k.held {
                    self.held.insert(name);
                } else {
                    out(name, false);
                }
            }
        }
    }

    pub(super) fn wheel(&mut self, lines: f32, pixels: f32, out: &mut Sink) {
        let mut notches = 0i64;
        let pixel = crate::shell::game_mode::PIXELS_PER_NOTCH;
        for (acc, v, per) in [(&mut self.lines, lines, 1.0), (&mut self.pixels, pixels, pixel)] {
            if !v.is_finite() || v == 0.0 {
                continue;
            }
            if *acc * v < 0.0 {
                *acc = 0.0;
            }
            *acc += v.clamp(-4096.0 * per, 4096.0 * per);
            let n = (*acc / per).trunc();
            *acc -= n * per;
            notches += n as i64;
        }
        let name = if notches > 0 { "wheel_up" } else { "wheel_dn" };
        for _ in 0..notches.unsigned_abs().min(u64::from(MAX_NOTCHES)) {
            if out(name, true) {
                out(name, false);
            }
        }
    }
}

#[cfg(test)]
mod tests;
