use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent, RawGamepadButtonChangedEvent, RawGamepadEvent};
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::level2::ui::keys::Input;

const MAX_PENDING: usize = 256;

// PORT(choice): a test run's script (`--script`, `--level-script`, only given on the game's command line as its other
// test options) presses keys and the test pad's buttons through Bevy's input messages, as the window system and a
// pad's backend do; no package and no player-facing path reaches it (the scripts' API has no input of its own), so no
// script can press a key for another. The console's tests had no such path in the shipped game.
#[derive(Resource, Default)]
pub(crate) struct ScriptInputs {
    pending: Vec<(String, bool)>,
    pad: Option<Entity>,
}

impl ScriptInputs {
    pub(crate) fn take(&mut self, mut steps: Vec<(String, bool)>) -> Vec<(String, bool)> {
        let room = MAX_PENDING.saturating_sub(self.pending.len());
        let over = steps.split_off(steps.len().min(room));
        self.pending.extend(steps);
        over
    }
}

#[derive(SystemParam)]
pub(super) struct InputMessages<'w> {
    keys: Option<ResMut<'w, Messages<KeyboardInput>>>,
    raw: Option<ResMut<'w, Messages<RawGamepadEvent>>>,
    connect: Option<ResMut<'w, Messages<GamepadConnectionEvent>>>,
}

pub(super) fn send(
    mut inputs: ResMut<ScriptInputs>,
    level: Option<ResMut<crate::shell::game_level::LevelGame>>,
    window: Query<Entity, With<PrimaryWindow>>,
    gamepads: Query<(), With<Gamepad>>,
    mut commands: Commands,
    mut messages: InputMessages,
) {
    if let Some(mut l) = level
        && !l.script_inputs.is_empty()
    {
        let steps = std::mem::take(&mut l.script_inputs);
        let over = inputs.take(steps);
        if !over.is_empty() {
            warn!("script input: {} level script steps not taken (at most {MAX_PENDING} wait)", over.len());
        }
    }
    if inputs.pending.is_empty() {
        return;
    }
    let InputMessages { keys, raw, connect } = &mut messages;
    let (Some(keys), Some(raw), Some(connect)) = (keys.as_deref_mut(), raw.as_deref_mut(), connect.as_deref_mut())
    else {
        warn!("script input: {} steps not taken (no keyboard or pad input in this app)", inputs.pending.len());
        inputs.pending.clear();
        return;
    };
    let pending = std::mem::take(&mut inputs.pending);
    let mut rest = Vec::new();
    for (id, down) in pending {
        if !rest.is_empty() {
            rest.push((id, down));
            continue;
        }
        let state = if down { ButtonState::Pressed } else { ButtonState::Released };
        let input = if id == "escape" { Some(Input::Key(KeyCode::Escape)) } else { Input::of_id(&id) };
        match input {
            None => warn!("script input: {id} is no key of the game's key table; not taken"),
            Some(Input::Key(key_code)) => {
                let Ok(window) = window.single() else {
                    warn!("script input: {id}: no window to take the key; not taken");
                    continue;
                };
                info!("script input: key {id} {}", if down { "pressed" } else { "released" });
                let logical_key = Key::Unidentified(NativeKey::Unidentified);
                keys.write(KeyboardInput { key_code, logical_key, state, text: None, repeat: false, window });
            }
            Some(Input::Pad(button)) => match inputs.pad.filter(|p| gamepads.contains(*p)) {
                Some(pad) => {
                    info!("script input: the test pad's {id} {}", if down { "pressed" } else { "released" });
                    let value = if down { 1.0 } else { 0.0 };
                    raw.write(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(pad, button, value)));
                }
                None => {
                    if inputs.pad.is_none() {
                        let pad = commands.spawn((Name::new("test pad"), crate::shell::game_mode::ScriptPad)).id();
                        let connection =
                            GamepadConnection::Connected { name: "test pad".into(), vendor_id: None, product_id: None };
                        connect.write(GamepadConnectionEvent::new(pad, connection));
                        info!("script input: the test pad connected (the scripts' pad)");
                        inputs.pad = Some(pad);
                    }
                    rest.push((id, down));
                }
            },
        }
    }
    inputs.pending = rest;
}
