use std::time::Duration;

use bevy::input::gamepad::GamepadButton;
use bevy::prelude::KeyCode;
use ssx_ui::game::loc::Localization;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::script) enum Input {
    Key(KeyCode),
    Pad(GamepadButton),
}

const A: &str = "TXT_AVA_MODS_GAME_A";
const B: &str = "TXT_AVA_MODS_GAME_B";
const X: &str = "TXT_AVA_MODS_GAME_X";
const Y: &str = "TXT_AVA_MODS_GAME_Y";
const LB: &str = "TXT_AVA_MODS_GAME_LB";
const RB: &str = "TXT_AVA_MODS_GAME_RB";
const LT: &str = "TXT_AVA_MODS_GAME_LT";
const RT: &str = "TXT_AVA_MODS_GAME_RT";
const START: &str = "TXT_AVA_MODS_GAME_START";
const BACK: &str = "TXT_AVA_MODS_GAME_BACK";
const LSTICK: &str = "TXT_AVA_MODS_GAME_LSTICK";
const RSTICK: &str = "TXT_AVA_MODS_GAME_RSTICK";
const RCLICK: &str = "TXT_AVA_MODS_GAME_RSTICK_CLICK";
const DPAD: &str = "TXT_AVA_MODS_GAME_DPAD";
const REWIND: &str = "TXT_AVA_MODS_GAME_REWIND";
const SEARCH: &str = "TXT_AVA_MODS_GAME_SEARCH";
const MONITOR: &str = "TXT_AVA_MODS_GAME_MONITOR";
const ALT_ENTER: &str = "TXT_AVA_MODS_GAME_ALT_ENTER";
const SKIP: &str = "TXT_AVA_MODS_GAME_SKIP";
const CHAT: &str = "TXT_AVA_MODS_GAME_CHAT";
const QUICK_CHAT: &str = "TXT_AVA_MODS_GAME_QUICK_CHAT";

type KeyRow = (KeyCode, &'static str, &'static str, &'static [&'static str]);

#[rustfmt::skip]
const KEYS: &[KeyRow] = &[
    (KeyCode::KeyA, "a", "A", &[LSTICK]), (KeyCode::KeyB, "b", "B", &[]), (KeyCode::KeyC, "c", "C", &[RT, BACK]),
    (KeyCode::KeyD, "d", "D", &[LSTICK]), (KeyCode::KeyE, "e", "E", &[RB]), (KeyCode::KeyF, "f", "F", &[SEARCH]),
    (KeyCode::KeyG, "g", "G", &[]), (KeyCode::KeyH, "h", "H", &[]), (KeyCode::KeyI, "i", "I", &[Y]),
    (KeyCode::KeyJ, "j", "J", &[X]), (KeyCode::KeyK, "k", "K", &[A]), (KeyCode::KeyL, "l", "L", &[B]),
    (KeyCode::KeyM, "m", "M", &[]), (KeyCode::KeyN, "n", "N", &[]), (KeyCode::KeyO, "o", "O", &[]),
    (KeyCode::KeyP, "p", "P", &[]), (KeyCode::KeyQ, "q", "Q", &[LB]), (KeyCode::KeyR, "r", "R", &[]),
    (KeyCode::KeyS, "s", "S", &[LSTICK]), (KeyCode::KeyT, "t", "T", &[CHAT]), (KeyCode::KeyU, "u", "U", &[]),
    (KeyCode::KeyV, "v", "V", &[BACK]), (KeyCode::KeyW, "w", "W", &[LSTICK]), (KeyCode::KeyX, "x", "X", &[X, RT]),
    (KeyCode::KeyY, "y", "Y", &[Y]), (KeyCode::KeyZ, "z", "Z", &[LT]),
    (KeyCode::Digit0, "0", "0", &[]), (KeyCode::Digit1, "1", "1", &[]), (KeyCode::Digit2, "2", "2", &[]),
    (KeyCode::Digit3, "3", "3", &[]), (KeyCode::Digit4, "4", "4", &[]), (KeyCode::Digit5, "5", "5", &[]),
    (KeyCode::Digit6, "6", "6", &[]), (KeyCode::Digit7, "7", "7", &[]), (KeyCode::Digit8, "8", "8", &[]),
    (KeyCode::Digit9, "9", "9", &[]),
    (KeyCode::F1, "f1", "F1", &[SKIP]), (KeyCode::F2, "f2", "F2", &[]), (KeyCode::F3, "f3", "F3", &[]),
    (KeyCode::F4, "f4", "F4", &[]), (KeyCode::F5, "f5", "F5", &[]), (KeyCode::F6, "f6", "F6", &[]),
    (KeyCode::F7, "f7", "F7", &[]), (KeyCode::F8, "f8", "F8", &[]), (KeyCode::F9, "f9", "F9", &[MONITOR]),
    (KeyCode::F10, "f10", "F10", &[]), (KeyCode::F11, "f11", "F11", &[]), (KeyCode::F12, "f12", "F12", &[]),
    (KeyCode::Numpad0, "num_0", "Num 0", &[]), (KeyCode::Numpad1, "num_1", "Num 1", &[]),
    (KeyCode::Numpad2, "num_2", "Num 2", &[RSTICK]), (KeyCode::Numpad3, "num_3", "Num 3", &[]),
    (KeyCode::Numpad4, "num_4", "Num 4", &[RSTICK]), (KeyCode::Numpad5, "num_5", "Num 5", &[RCLICK]),
    (KeyCode::Numpad6, "num_6", "Num 6", &[RSTICK]), (KeyCode::Numpad7, "num_7", "Num 7", &[]),
    (KeyCode::Numpad8, "num_8", "Num 8", &[RSTICK]), (KeyCode::Numpad9, "num_9", "Num 9", &[]),
    (KeyCode::NumpadAdd, "num_add", "Num +", &[]), (KeyCode::NumpadSubtract, "num_sub", "Num -", &[]),
    (KeyCode::NumpadMultiply, "num_mul", "Num *", &[]), (KeyCode::NumpadDivide, "num_div", "Num /", &[]),
    (KeyCode::NumpadDecimal, "num_dec", "Num .", &[]), (KeyCode::NumpadEnter, "num_enter", "Num Enter", &[]),
    (KeyCode::ArrowUp, "up", "Up", &[LSTICK, DPAD]), (KeyCode::ArrowDown, "down", "Down", &[LSTICK, DPAD]),
    (KeyCode::ArrowLeft, "left", "Left", &[LSTICK, DPAD]), (KeyCode::ArrowRight, "right", "Right", &[LSTICK, DPAD]),
    (KeyCode::Space, "space", "Space", &[A]), (KeyCode::Enter, "enter", "Enter", &[START]),
    (KeyCode::Backspace, "backspace", "Backspace", &[B, REWIND]), (KeyCode::Tab, "tab", "Tab", &[]),
    (KeyCode::Insert, "insert", "Insert", &[]), (KeyCode::Delete, "delete", "Delete", &[]),
    (KeyCode::Home, "home", "Home", &[]), (KeyCode::End, "end", "End", &[]),
    (KeyCode::PageUp, "page_up", "Page Up", &[LT]), (KeyCode::PageDown, "page_down", "Page Down", &[RT]),
    (KeyCode::Comma, "comma", ",", &[]), (KeyCode::Period, "period", ".", &[]), (KeyCode::Slash, "slash", "/", &[]),
    (KeyCode::Semicolon, "semicolon", ";", &[]), (KeyCode::Quote, "quote", "'", &[]),
    (KeyCode::BracketLeft, "bracket_left", "[", &[]), (KeyCode::BracketRight, "bracket_right", "]", &[]),
    (KeyCode::Backslash, "backslash", "\\", &[]), (KeyCode::Minus, "minus", "-", &[]),
    (KeyCode::Equal, "equal", "=", &[]), (KeyCode::Backquote, "backquote", "`", &[]),
    (KeyCode::ShiftLeft, "shift_left", "Left Shift", &[RT]),
    (KeyCode::ShiftRight, "shift_right", "Right Shift", &[RT]),
    (KeyCode::ControlLeft, "control_left", "Left Ctrl", &[LT]),
    (KeyCode::ControlRight, "control_right", "Right Ctrl", &[LT]),
    (KeyCode::AltLeft, "alt_left", "Left Alt", &[ALT_ENTER]),
    (KeyCode::AltRight, "alt_right", "Right Alt", &[ALT_ENTER]),
    (KeyCode::Pause, "pause", "Pause", &[]), (KeyCode::ScrollLock, "scroll_lock", "Scroll Lock", &[]),
];

type PadRow = (GamepadButton, &'static str, &'static str, &'static [&'static str]);

#[rustfmt::skip]
const PADS: &[PadRow] = &[
    (GamepadButton::South, "pad:a", "TXT_AVA_MODS_PAD_A", &[A]),
    (GamepadButton::East, "pad:b", "TXT_AVA_MODS_PAD_B", &[B]),
    (GamepadButton::West, "pad:x", "TXT_AVA_MODS_PAD_X", &[X]),
    (GamepadButton::North, "pad:y", "TXT_AVA_MODS_PAD_Y", &[Y]),
    (GamepadButton::LeftTrigger, "pad:lb", "TXT_AVA_MODS_PAD_LB", &[LB]),
    (GamepadButton::RightTrigger, "pad:rb", "TXT_AVA_MODS_PAD_RB", &[RB]),
    (GamepadButton::LeftTrigger2, "pad:lt", "TXT_AVA_MODS_PAD_LT", &[LT]),
    (GamepadButton::RightTrigger2, "pad:rt", "TXT_AVA_MODS_PAD_RT", &[RT]),
    (GamepadButton::Select, "pad:back", "TXT_AVA_MODS_PAD_BACK", &[BACK]),
    (GamepadButton::Start, "pad:start", "TXT_AVA_MODS_PAD_START", &[START]),
    (GamepadButton::Mode, "pad:guide", "TXT_AVA_MODS_PAD_GUIDE", &[]),
    (GamepadButton::LeftThumb, "pad:ls", "TXT_AVA_MODS_PAD_LS", &[QUICK_CHAT]),
    (GamepadButton::RightThumb, "pad:rs", "TXT_AVA_MODS_PAD_RS", &[RCLICK, SEARCH]),
    (GamepadButton::DPadUp, "pad:up", "TXT_AVA_MODS_PAD_UP", &[DPAD]),
    (GamepadButton::DPadDown, "pad:down", "TXT_AVA_MODS_PAD_DOWN", &[DPAD]),
    (GamepadButton::DPadLeft, "pad:left", "TXT_AVA_MODS_PAD_LEFT", &[DPAD]),
    (GamepadButton::DPadRight, "pad:right", "TXT_AVA_MODS_PAD_RIGHT", &[DPAD]),
    (GamepadButton::C, "pad:c", "TXT_AVA_MODS_PAD_C", &[]),
    (GamepadButton::Z, "pad:z", "TXT_AVA_MODS_PAD_Z", &[]),
];

impl Input {
    pub(super) fn id(self) -> Option<&'static str> {
        self.row().map(|r| r.0)
    }

    pub(in crate::script) fn of_id(id: &str) -> Option<Input> {
        KEYS.iter()
            .find(|r| r.1 == id)
            .map(|r| Input::Key(r.0))
            .or_else(|| PADS.iter().find(|r| r.1 == id).map(|r| Input::Pad(r.0)))
    }

    pub(super) fn row(self) -> Option<(&'static str, &'static str, &'static [&'static str])> {
        match self {
            Input::Key(k) => KEYS.iter().find(|r| r.0 == k).map(|r| (r.1, r.2, r.3)),
            Input::Pad(b) => PADS.iter().find(|r| r.0 == b).map(|r| (r.1, r.2, r.3)),
        }
    }

    pub(super) fn name(self, loc: &mut Localization) -> Option<String> {
        let (_, name, _) = self.row()?;
        Some(match self {
            Input::Key(_) => name.to_string(),
            Input::Pad(_) => loc.text(name),
        })
    }

    pub(super) fn clashes(self) -> &'static [&'static str] {
        self.row().map_or(&[], |r| r.2)
    }

    // PORT(choice): a package's action takes any key of the key table and any pad button but B (the menus' back, which
    // cancels a reading), the guide (the system's: Steam, the OS) and C / Z (buttons the Xbox 360 pad lacks, with no
    // `components.ButtonCallout` glyph); a button the ride also reads is shown with its role, never refused. The
    // console had no rebinding.
    pub(super) fn for_action(self) -> bool {
        match self {
            Input::Key(_) => self.id().is_some(),
            Input::Pad(b) => {
                self.id().is_some()
                    && !matches!(b, GamepadButton::East | GamepadButton::Mode | GamepadButton::C | GamepadButton::Z)
            }
        }
    }

    pub(super) fn ride_role(self, classic: bool) -> Option<&'static str> {
        use GamepadButton as G;
        let Input::Pad(b) = self else { return None };
        Some(match (b, classic) {
            (G::South, false) => "TXT_AVA_MODS_ROLE_A_STANDARD",
            (G::South, true) => "TXT_AVA_MODS_ROLE_A_CLASSIC",
            (G::West, false) => "TXT_AVA_MODS_ROLE_X_STANDARD",
            (G::West, true) => "TXT_AVA_MODS_ROLE_X_CLASSIC",
            (G::North, false) => "TXT_AVA_MODS_ROLE_Y_STANDARD",
            (G::North, true) => "TXT_AVA_MODS_ROLE_Y_CLASSIC",
            (G::LeftTrigger, false) => "TXT_AVA_MODS_ROLE_LB_STANDARD",
            (G::RightTrigger, false) => "TXT_AVA_MODS_ROLE_RB_STANDARD",
            (G::LeftTrigger2, false) => "TXT_AVA_MODS_ROLE_LT_STANDARD",
            (G::RightTrigger2, false) => "TXT_AVA_MODS_ROLE_RT_STANDARD",
            (G::LeftTrigger | G::RightTrigger | G::LeftTrigger2 | G::RightTrigger2, true) => {
                "TXT_AVA_MODS_ROLE_SHOULDER_CLASSIC"
            }
            (G::Select, _) => "TXT_AVA_MODS_ROLE_BACK",
            (G::Start, _) => "TXT_AVA_MODS_ROLE_START",
            (G::RightThumb, true) => "TXT_AVA_MODS_ROLE_R3_CLASSIC",
            (G::DPadUp | G::DPadDown | G::DPadLeft | G::DPadRight, true) => "TXT_AVA_MODS_ROLE_DPAD_CLASSIC",
            _ => return None,
        })
    }

    pub(super) fn glyph(self) -> Option<&'static str> {
        use GamepadButton as G;
        let Input::Pad(b) = self else { return None };
        Some(match b {
            G::South => "CALLOUT_FACE_BUTTON_PRIMARY",
            G::East => "CALLOUT_FACE_BUTTON_SECONDARY",
            G::West => "CALLOUT_FACE_BUTTON_TERTIARY",
            G::North => "CALLOUT_FACE_BUTTON_QUATERNARY",
            G::LeftTrigger => "CALLOUT_L1",
            G::RightTrigger => "CALLOUT_R1",
            G::LeftTrigger2 => "CALLOUT_L2",
            G::RightTrigger2 => "CALLOUT_R2",
            G::Select => "CALLOUT_SELECT",
            G::Start => "CALLOUT_START",
            G::LeftThumb => "CALLOUT_L3",
            G::RightThumb => "CALLOUT_R3",
            G::DPadUp => "CALLOUT_DPAD_UP",
            G::DPadDown => "CALLOUT_DPAD_DOWN",
            G::DPadLeft => "CALLOUT_DPAD_LEFT",
            G::DPadRight => "CALLOUT_DPAD_RIGHT",
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    Wait,
    Cancel,
    Take(Input),
}

pub(super) fn reading(
    first: bool,
    pressed: &[Input],
    waited: Duration,
    limit: Duration,
    takes: fn(Input) -> bool,
) -> Reading {
    if first {
        return Reading::Wait;
    }
    let cancel = pressed.iter().any(|i| matches!(i, Input::Key(KeyCode::Escape) | Input::Pad(GamepadButton::East)));
    if cancel || waited >= limit {
        return Reading::Cancel;
    }
    pressed.iter().copied().find(|i| i.id().is_some() && takes(*i)).map_or(Reading::Wait, Reading::Take)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_kept_and_read_back() {
        let port: std::collections::BTreeMap<String, String> =
            ssx_ui::game::port::builtin_strings().unwrap().into_iter().collect();
        let all = KEYS.iter().map(|r| Input::Key(r.0)).chain(PADS.iter().map(|r| Input::Pad(r.0)));
        let mut seen = std::collections::BTreeSet::new();
        for i in all {
            let id = i.id().unwrap();
            assert!(ssx_assets::mod_menus::key_id(id), "{id}");
            assert!(seen.insert(id), "{id} twice");
            assert_eq!(Input::of_id(id), Some(i));
            let (_, name, _) = i.row().unwrap();
            match i {
                Input::Key(_) => assert!(!name.is_empty(), "{id}"),
                Input::Pad(_) => assert!(port.get(name).is_some_and(|t| !t.is_empty()), "{id}: {name}"),
            }
        }
        assert_eq!(Input::Key(KeyCode::Escape).id(), None, "Escape cancels the reading");
    }

    #[test]
    fn the_suggestable_keys_are_the_keys_the_scripts_see() {
        use ssx_content::manifest::actions::SUGGESTABLE_KEYS;
        use ssx_script::host::game::keys::{BINDABLE, READ_BY_THE_GAME};
        let seen = crate::script::snapshot::KEYS;
        // (the Enhanced Menus game update binds more (mods' own menus: the arrows, the pads, the mouse), never
        // suggested for an action)
        assert_eq!(SUGGESTABLE_KEYS.len(), seen.len());
        assert!(seen.len() < BINDABLE.len());
        for id in SUGGESTABLE_KEYS {
            let Some(Input::Key(code)) = Input::of_id(id) else { panic!("{id}: no key of the table") };
            let name = seen.iter().find(|(k, _)| *k == code).map(|(_, n)| *n);
            assert!(name.is_some_and(|n| BINDABLE.contains(&n)), "{id}: {name:?}");
        }
        for (code, name) in seen {
            let key = Input::Key(*code);
            assert!(BINDABLE.contains(name), "{name}");
            assert!(key.clashes().is_empty() && key.for_action(), "{name}: {:?}", key.clashes());
        }
        for (name, _) in READ_BY_THE_GAME {
            let key = Input::of_id(name).unwrap_or_else(|| panic!("{name}: no key of the table"));
            assert!(!key.clashes().is_empty(), "{name}: the game reads it");
        }
    }

    #[test]
    fn the_menu_keys_are_the_keys_the_menus_read() {
        use crate::shell::game_mode::{KeyboardStart, keyboard_frame};
        use ssx_content::manifest::actions::{MENU_KEYS, SUGGESTABLE_KEYS};
        use ssx_ui::game::input::reader::DeviceFrame;
        let mut read: Vec<&str> = KEYS
            .iter()
            .filter(|r| {
                let mut keys = bevy::input::ButtonInput::<KeyCode>::default();
                keys.press(r.0);
                keyboard_frame(&keys, KeyboardStart::Menus, true) != DeviceFrame::default()
            })
            .map(|r| r.1)
            .collect();
        read.sort_unstable();
        let mut want = MENU_KEYS.to_vec();
        want.sort_unstable();
        assert_eq!(read, want);
        assert!(MENU_KEYS.iter().all(|k| !SUGGESTABLE_KEYS.contains(k) && Input::of_id(k).is_some()));
    }

    #[test]
    fn a_reading_takes_the_first_press_after_its_own() {
        let limit = Duration::from_secs(10);
        let (ls, guide) = (Input::Pad(GamepadButton::LeftThumb), Input::Pad(GamepadButton::Mode));
        let n7 = Input::Key(KeyCode::Numpad7);
        let r = |first, pressed: &[Input], s, takes| reading(first, pressed, Duration::from_secs(s), limit, takes);
        assert_eq!(r(true, &[n7], 0, Input::for_action), Reading::Wait);
        assert_eq!(r(false, &[], 3, Input::for_action), Reading::Wait);
        assert_eq!(r(false, &[n7, Input::Key(KeyCode::Escape)], 3, Input::for_action), Reading::Cancel);
        assert_eq!(r(false, &[Input::Pad(GamepadButton::East)], 3, |_| true), Reading::Cancel);
        assert_eq!(r(false, &[], 10, Input::for_action), Reading::Cancel);
        assert_eq!(r(false, &[guide, ls], 3, Input::for_action), Reading::Take(ls));
        assert_eq!(r(false, &[guide, ls], 3, |_| true), Reading::Take(guide));
        assert_eq!(r(false, &[Input::Key(KeyCode::Escape)], 0, |_| true), Reading::Cancel);
        assert_eq!(r(false, &[Input::Key(KeyCode::Fn), n7], 3, Input::for_action), Reading::Take(n7));
    }

    #[test]
    fn an_actions_pad_buttons_have_glyphs_and_roles() {
        for (b, ..) in PADS {
            let i = Input::Pad(*b);
            let taken = !matches!(b, GamepadButton::East | GamepadButton::Mode | GamepadButton::C | GamepadButton::Z);
            assert_eq!(i.for_action(), taken, "{b:?}");
            if taken {
                assert!(i.glyph().is_some(), "{b:?}");
            }
        }
        let role = |b, classic| Input::Pad(b).ride_role(classic);
        assert_eq!(role(GamepadButton::LeftThumb, false), None);
        assert_eq!(role(GamepadButton::LeftThumb, true), None);
        assert_eq!(role(GamepadButton::RightThumb, false), None);
        assert_eq!(role(GamepadButton::RightThumb, true), Some("TXT_AVA_MODS_ROLE_R3_CLASSIC"));
        assert_eq!(role(GamepadButton::DPadUp, false), None);
        assert_eq!(role(GamepadButton::LeftTrigger, true), Some("TXT_AVA_MODS_ROLE_SHOULDER_CLASSIC"));
        assert_eq!(Input::Key(KeyCode::KeyK).ride_role(false), None);
    }
}
