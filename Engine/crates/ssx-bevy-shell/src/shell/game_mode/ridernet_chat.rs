use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::ride::Ride;
use ssx_ui::game::fe::ava::session::chat::{PadKey, StickClick, StickPress};

#[derive(SystemParam)]
pub struct ChatKeys<'w, 's> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    pads: Query<'w, 's, &'static Gamepad>,
    ride: Option<Res<'w, Ride>>,
    time: Res<'w, Time<Real>>,
    state: Local<'s, Held>,
}

#[derive(Default)]
struct Held {
    open: bool,
    stick: StickClick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatKey {
    Open { quick: bool },
    Join { pad: bool },
}

const TILT: f32 = 0.4;

impl ChatKeys<'_, '_> {
    pub fn pressed(&mut self, ui: &mut GameUiRes, watching: bool) -> Option<ChatKey> {
        let was_open = std::mem::replace(&mut self.state.open, ui.chat_held());
        let classic = self.ride.as_ref().is_some_and(|r| r.classic());
        let before_start = self.ride.as_ref().is_some_and(|r| r.hold || r.state.start.is_some());
        let (mut down, mut went, mut tilted) = (false, false, false);
        for p in &self.pads {
            let click = GamepadButton::LeftThumb;
            if p.pressed(click) || p.just_pressed(click) || p.just_released(click) {
                down |= p.pressed(click);
                went |= p.just_pressed(click);
                tilted |= p.left_stick().abs().max_element() > TILT;
            }
        }
        let stick = self.state.stick.step(down, went, tilted, self.time.delta_secs());
        let quick = match ui.chat_pad_key(classic || watching, before_start) {
            PadKey::DpadLeft => self.pads.iter().any(|p| p.just_pressed(GamepadButton::DPadLeft)),
            PadKey::StickHeld => stick == Some(StickPress::Held),
        };
        // PORT(choice): T everywhere the chat is, Enter in the ride alone: before the start it is the skip's A, on the
        // pause and the results the menu's START. The console had no text chat.
        let riding = ui.fe.as_ref().is_some_and(|fe| fe.screen == ssx_ui::game::fe::screens::id::HUD)
            && self.ride.is_some()
            && !before_start;
        let enter = riding
            && !was_open
            && self.keys.just_pressed(KeyCode::Enter)
            && !ssx_bevy_core::world_bridge::alt_held(&self.keys);
        if self.keys.just_pressed(KeyCode::F1) {
            Some(ChatKey::Join { pad: false })
        } else if stick == Some(StickPress::Clicked) {
            Some(ChatKey::Join { pad: true })
        } else if self.keys.just_pressed(KeyCode::KeyT) || enter {
            Some(ChatKey::Open { quick: false })
        } else {
            quick.then_some(ChatKey::Open { quick: true })
        }
    }
}

fn takes_keys(ui: &GameUiRes, capture: &super::MenuCapture) -> bool {
    ui.ridernet_chat_up() && !capture.held() && super::capture::shut(ui, false).is_none()
}

pub(super) fn keys(mut chat: ChatKeys, capture: Res<super::MenuCapture>, mut ui: ResMut<GameUiRes>) {
    if !ui.ridernet_chat_up() {
        return;
    }
    match chat.pressed(&mut ui, false) {
        Some(ChatKey::Open { quick }) if takes_keys(&ui, &capture) => {
            let opened = ui.chat_open(quick);
            info!("RiderNet's chat: its key (quick {quick}): {}", if opened { "opened" } else { "not opened" });
        }
        Some(ChatKey::Join { pad }) if takes_keys(&ui, &capture) || ui.chat_held() && !capture.held() => {
            let joined = ui.chat_join(pad);
            info!("RiderNet's chat: Quick Join's key (pad {pad}): {}", if joined { "joined" } else { "no card" });
        }
        _ => {}
    }
}

pub(super) fn hold_ride(
    session: Option<Res<crate::shell::live::LiveSession>>,
    ui: Res<GameUiRes>,
    ride: Option<ResMut<Ride>>,
) {
    if session.is_none()
        && let Some(mut ride) = ride
        && ride.chat_held != ui.chat_held()
    {
        ride.hold_for_chat(ui.chat_held());
    }
}

#[cfg(test)]
mod tests {
    use super::super::{KeyboardStart, keyboard_frame};
    use super::*;
    use ssx_ui::game::input::reader::{
        ButtonFrame, DEVICES, DeviceFrame, LEFT_STICK_CLICK, PadReader, RIGHT_STICK_CLICK, ReadContext,
    };
    use ssx_ui::game::input::{Button, InputProvider};

    fn heard(slot: usize, search: bool) -> Option<u8> {
        let (mut reader, mut out) = (PadReader::default(), InputProvider::default());
        let mut frame = DeviceFrame { triggers: Some([0.0; 2]), ..DeviceFrame::default() };
        frame.buttons[slot] = ButtonFrame { held: true, pressed: true, released: false };
        reader.set_frame(0, frame);
        reader.frame(1.0 / 30.0, 1.0 / 30.0);
        reader.poll([true; DEVICES]);
        reader.read(ReadContext { search, ..ReadContext::default() }, &mut out);
        out.last_press_device()
    }

    #[test]
    fn no_screen_reads_the_chats_keys() {
        for search in [false, true] {
            assert_eq!(heard(LEFT_STICK_CLICK, search), None);
            assert_eq!(heard(RIGHT_STICK_CLICK, search).is_some(), search, "why it is not the right one");
            for start in [KeyboardStart::Menus, KeyboardStart::Level] {
                for key in [KeyCode::KeyT, KeyCode::F1] {
                    let mut keys = ButtonInput::<KeyCode>::default();
                    keys.press(key);
                    assert_eq!(keyboard_frame(&keys, start, search), DeviceFrame::default(), "{key:?}");
                }
            }
        }
        assert_eq!(ssx_ui::game::fe::ava::session::chat::JOIN_KEY, "F1");
        assert!(ssx_ui::game::input::reader::button_slot(Button::Ras).is_some_and(|s| s != LEFT_STICK_CLICK));
    }
}
