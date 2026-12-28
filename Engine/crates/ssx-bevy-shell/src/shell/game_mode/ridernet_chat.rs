use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::ride::Ride;
use ssx_ui::game::fe::ava::session::chat::{PadKey, STICK_HELD_SECONDS};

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
    stick: f32,
}

impl ChatKeys<'_, '_> {
    pub fn pressed(&mut self, ui: &mut GameUiRes, watching: bool) -> Option<bool> {
        let was_open = std::mem::replace(&mut self.state.open, ui.chat_held());
        let classic = self.ride.as_ref().is_some_and(|r| r.classic());
        let before_start = self.ride.as_ref().is_some_and(|r| r.hold || r.state.start.is_some());
        let quick = match ui.chat_pad_key(classic || watching, before_start) {
            PadKey::DpadLeft => self.pads.iter().any(|p| p.just_pressed(GamepadButton::DPadLeft)),
            PadKey::StickHeld => {
                let before = self.state.stick;
                let held = self.pads.iter().any(|p| p.pressed(GamepadButton::LeftThumb));
                self.state.stick = if held { before + self.time.delta_secs() } else { 0.0 };
                before < STICK_HELD_SECONDS && self.state.stick >= STICK_HELD_SECONDS
            }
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
        if self.keys.just_pressed(KeyCode::KeyT) || enter { Some(false) } else { quick.then_some(true) }
    }
}

fn takes_keys(ui: &GameUiRes, capture: &super::MenuCapture) -> bool {
    ui.ridernet_chat_up() && !capture.held() && super::capture::shut(ui, false).is_none()
}

pub(super) fn keys(mut chat: ChatKeys, capture: Res<super::MenuCapture>, mut ui: ResMut<GameUiRes>) {
    if !ui.ridernet_chat_up() {
        return;
    }
    let Some(quick) = chat.pressed(&mut ui, false) else { return };
    if !takes_keys(&ui, &capture) {
        return;
    }
    let opened = ui.chat_open(quick);
    info!("RiderNet's chat: its key (quick {quick}): {}", if opened { "opened" } else { "not opened" });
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
