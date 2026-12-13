use bevy::prelude::*;
use ssx_ui::game::input::KEYBOARD_DEVICE;
use ssx_ui::game::input::reader::{self as r, BUTTONS, ButtonFrame, DEVICES, DeviceFrame};

const STICK_REST: f32 = 0.28;
const TRIGGER_PRESS: f32 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DeviceMask {
    buttons: [bool; BUTTONS],
    sticks: [bool; 2],
    triggers: [bool; 2],
}

#[derive(Resource, Debug, Default)]
pub struct MenuCapture {
    wanted: bool,
    released: u32,
    open: bool,
    held: bool,
    masks: [DeviceMask; DEVICES],
    pointer: [bool; 3],
}

impl MenuCapture {
    pub fn scripts_say(&mut self, word: Option<u32>) {
        self.wanted = word == Some(self.released);
    }

    pub fn released(&self) -> u32 {
        self.released
    }

    pub fn open(&self) -> bool {
        self.open
    }

    pub fn held(&self) -> bool {
        self.held
    }

    pub fn release(&mut self, why: &str) {
        self.released = self.released.wrapping_add(1);
        if self.wanted || self.held {
            info!("shell: the menu keys let go ({why})");
        }
        self.wanted = false;
        self.held = false;
    }

    pub fn frame(&mut self, way_out: Option<&str>, shut: Option<&str>) {
        if let Some(why) = way_out {
            self.release(why);
        }
        if let Some(why) = shut
            && self.wanted
        {
            self.release(why);
        }
        self.open = shut.is_none();
        let held = self.open && self.wanted;
        if held != self.held {
            info!("shell: the menu keys {}", if held { "held from the game's screens by a package" } else { "let go" });
        }
        self.held = held;
    }

    pub fn device_frame(&mut self, device: usize, mut f: DeviceFrame) -> DeviceFrame {
        let keyboard = device == usize::from(KEYBOARD_DEVICE);
        let held = self.held;
        let Some(m) = self.masks.get_mut(device) else { return f };
        for (s, (kept, b)) in m.buttons.iter_mut().zip(f.buttons.iter_mut()).enumerate() {
            if s == r::START && !keyboard {
                continue;
            }
            *kept |= held;
            if !*kept {
                continue;
            }
            if !held && b.released && b.held && b.pressed {
                *kept = false;
                *b = ButtonFrame { held: true, pressed: true, released: false };
            } else {
                if !held && !b.held && !b.pressed {
                    *kept = false;
                }
                *b = ButtonFrame::default();
            }
        }
        for (k, kept) in m.sticks.iter_mut().enumerate() {
            let (x, y) = (f.sticks[2 * k], f.sticks[2 * k + 1]);
            *kept |= held;
            if *kept {
                if !held && x.abs() <= STICK_REST && y.abs() <= STICK_REST {
                    *kept = false;
                } else {
                    (f.sticks[2 * k], f.sticks[2 * k + 1]) = (0.0, 0.0);
                }
            }
        }
        if let Some(t) = f.triggers.as_mut() {
            for (kept, v) in m.triggers.iter_mut().zip(t.iter_mut()) {
                *kept |= held;
                if *kept {
                    if !held && *v < TRIGGER_PRESS {
                        *kept = false;
                    } else {
                        *v = 0.0;
                    }
                }
            }
        }
        f
    }

    pub fn pointer_button(&mut self, button: usize, down: bool) -> bool {
        let Some(kept) = self.pointer.get_mut(button) else { return true };
        if self.held && down {
            *kept = true;
        }
        if *kept {
            if !down {
                *kept = false;
            }
            return false;
        }
        true
    }

    pub fn keep_pointer_button(&mut self, button: usize) {
        if let Some(kept) = self.pointer.get_mut(button) {
            *kept = true;
        }
    }
}

// PORT(choice): a package may hold the menu keys in a ride and on the pause menu too, so its menu opens anywhere; Escape
// or a pad's Start takes them back there as in the menus, and the screens below still shut it. The console had no
// packages.
pub(super) fn shut(ui: &ssx_ui::game::GameUi, movie: bool) -> Option<&'static str> {
    let fe = ui.fe.as_ref();
    if ui.mod_menu_active() {
        Some("the Mods screens are up")
    } else if fe.is_some_and(|f| !f.popups.stack.is_empty()) {
        Some("a popup is up")
    } else if ui.hud.hint.takes_input() {
        Some("a tutorial hint is up")
    } else if ui.text_focused() {
        Some("a text field has the keyboard")
    } else if fe.is_some_and(|f| f.pads.system_ui) {
        Some("the system UI is up")
    } else if movie {
        Some("a movie plays")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
