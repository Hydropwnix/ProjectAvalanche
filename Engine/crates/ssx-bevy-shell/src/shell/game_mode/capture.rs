use bevy::prelude::*;
use ssx_ui::game::input::KEYBOARD_DEVICE;
use ssx_ui::game::input::reader::{self as r, BUTTONS, ButtonFrame, DEVICES, DeviceFrame};

use super::pads::KeyboardStart;
use crate::shell::game_level::LevelGame;
use ssx_bevy_world::ride::Ride;

const STICK_REST: f32 = 0.28;
const TRIGGER_PRESS: f32 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DeviceMask {
    buttons: [bool; BUTTONS],
    sticks: [bool; 2],
    triggers: [bool; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Menus,
    Loading,
    Ride,
    Pause,
    Results,
}

impl Place {
    fn name(self) -> &'static str {
        match self {
            Place::Menus => "the menus",
            Place::Loading => "a level's loading",
            Place::Ride => "a ride",
            Place::Pause => "the pause menu",
            Place::Results => "the results",
        }
    }
}

pub(super) fn place(ui: &ssx_ui::game::GameUi, level: Option<&LevelGame>) -> Place {
    use ssx_ui::game::fe::screens::id;
    let fe = ui.fe.as_ref();
    match level {
        _ if fe.is_some_and(|f| f.screen == id::LOADING) => Place::Loading,
        None => Place::Menus,
        Some(l) if !l.is_up() => Place::Loading,
        Some(l) if !l.takes_input() => Place::Results,
        Some(_) if fe.is_some_and(|f| f.game_pause.paused || f.screen != id::HUD) => Place::Pause,
        Some(_) => Place::Ride,
    }
}

#[derive(Resource, Debug, Default)]
pub struct MenuCapture {
    wanted: bool,
    released: u32,
    place: Place,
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

    pub fn placements_open(&self) -> bool {
        self.open && !self.held && !self.in_ride()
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

    pub fn in_ride(&self) -> bool {
        matches!(self.place, Place::Ride | Place::Pause)
    }

    pub fn frame(&mut self, way_out: Option<&str>, shut: Option<&str>, place: Place) {
        if let Some(why) = way_out {
            self.release(why);
        }
        let was = std::mem::replace(&mut self.place, place);
        if was != place {
            self.release(&format!("from {} to {}", was.name(), place.name()));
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

    pub fn device_frame(&mut self, device: usize, mut f: DeviceFrame, start: KeyboardStart) -> DeviceFrame {
        let menu_start = device == usize::from(KEYBOARD_DEVICE) && start == KeyboardStart::Menus;
        let held = self.held;
        let Some(m) = self.masks.get_mut(device) else { return f };
        for (s, (kept, b)) in m.buttons.iter_mut().zip(f.buttons.iter_mut()).enumerate() {
            if s == r::START && !menu_start {
                *kept = false;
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

pub(super) fn hold_ride(
    capture: Res<MenuCapture>,
    ride: Option<ResMut<Ride>>,
    (keys, pads): (Res<ButtonInput<KeyCode>>, Query<(Entity, &Gamepad)>),
) {
    if let Some(mut ride) = ride
        && ride.menu_keys_held() != capture.held()
    {
        ride.hold_for_menu_keys(capture.held(), &keys, pads.iter());
    }
}

// PORT(choice): a package may hold the menu keys on the front end's screens, in a ride, on the pause menu and on the
// results, so its menu opens anywhere (`captureMenuKeys`; a server's resource not in a ride or on the pause menu), and
// never over a screen the player must be able to leave or to answer: the packages' Mods screens (where a package is
// switched off), a popup, a tutorial hint, the chat, a text field, the system UI, a movie. The console had no packages.
pub(super) fn shut(ui: &ssx_ui::game::GameUi, movie: bool) -> Option<&'static str> {
    let fe = ui.fe.as_ref();
    if ui.mod_menu_active() {
        Some("the Mods screens are up")
    } else if fe.is_some_and(|f| !f.popups.stack.is_empty()) {
        Some("a popup is up")
    } else if ui.hud.hint.takes_input() {
        Some("a tutorial hint is up")
    } else if ui.chat_held() {
        Some("the chat is up")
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
