use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent,
    RawGamepadEvent,
};
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::level2::ui::keys::Input;
use ssx_ui::game::fe::host::{PadAxis, axis_input};

const MAX_PENDING: usize = 256;

enum Press {
    Key(KeyCode),
    Pad(PadPress),
}

enum PadPress {
    Button(GamepadButton),
    Axis(GamepadAxis, f32),
}

fn bevy_axis(axis: PadAxis) -> GamepadAxis {
    match axis {
        PadAxis::LeftX => GamepadAxis::LeftStickX,
        PadAxis::LeftY => GamepadAxis::LeftStickY,
        PadAxis::RightX => GamepadAxis::RightStickX,
        PadAxis::RightY => GamepadAxis::RightStickY,
    }
}

// PORT(choice): a test run's script (`--script`, `--level-script`, only given on the game's command line as its other
// test options) presses keys and the test pad's buttons and moves its sticks through Bevy's input messages, as the
// window system and a pad's backend do (the mouse's buttons and wheel as the window system does); no package and no
// player-facing path reaches it (the scripts' API has no input of its own), so no script can press a key for another.
// The console's tests had no such path in the shipped game.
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
    mouse: Option<ResMut<'w, Messages<MouseButtonInput>>>,
    wheel: Option<ResMut<'w, Messages<MouseWheel>>>,
}

enum Mouse {
    Button(MouseButton),
    Notch(f32),
}

impl Mouse {
    fn of_id(id: &str) -> Option<Mouse> {
        Some(match id {
            "mouse:left" => Mouse::Button(MouseButton::Left),
            "mouse:right" => Mouse::Button(MouseButton::Right),
            "mouse:middle" => Mouse::Button(MouseButton::Middle),
            "wheel:up" => Mouse::Notch(1.0),
            "wheel:down" => Mouse::Notch(-1.0),
            _ => return None,
        })
    }
}

pub(super) fn send(
    mut inputs: ResMut<ScriptInputs>,
    level: Option<ResMut<crate::shell::game_level::LevelGame>>,
    window: Query<Entity, With<PrimaryWindow>>,
    gamepads: Query<(), With<Gamepad>>,
    frame: Res<bevy::diagnostic::FrameCount>,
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
    let InputMessages { keys, raw, connect, mouse, wheel } = &mut messages;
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
        if let Some(m) = Mouse::of_id(&id) {
            let Ok(window) = window.single() else {
                warn!("script input: {id}: no window to take the mouse; not taken");
                continue;
            };
            match (m, mouse.as_deref_mut(), wheel.as_deref_mut()) {
                (Mouse::Button(button), Some(mouse), _) => {
                    info!("script input: mouse {id} {}", if down { "pressed" } else { "released" });
                    mouse.write(MouseButtonInput { button, state, window });
                }
                (Mouse::Notch(y), _, Some(wheel)) => {
                    if down {
                        info!("script input: {id} a notch");
                        let (unit, phase) = (MouseScrollUnit::Line, TouchPhase::Moved);
                        wheel.write(MouseWheel { unit, x: 0.0, y, window, phase });
                    }
                }
                _ => warn!("script input: {id}: no mouse input in this app; not taken"),
            }
            continue;
        }
        let axis = match axis_input(&id) {
            Some(Ok((axis, value))) => Some((bevy_axis(axis), if down { value } else { 0.0 })),
            Some(Err(e)) => {
                warn!("script input: {id}: {e:#}; not taken");
                continue;
            }
            None => None,
        };
        let press = match axis {
            Some((axis, value)) => Some(Press::Pad(PadPress::Axis(axis, value))),
            None if id == "escape" => Some(Press::Key(KeyCode::Escape)),
            None => Input::of_id(&id).map(|i| match i {
                Input::Key(key) => Press::Key(key),
                Input::Pad(button) => Press::Pad(PadPress::Button(button)),
            }),
        };
        match press {
            None => warn!("script input: {id} is no key of the game's key table; not taken"),
            Some(Press::Key(key_code)) => {
                let Ok(window) = window.single() else {
                    warn!("script input: {id}: no window to take the key; not taken");
                    continue;
                };
                info!("script input: key {id} {}", if down { "pressed" } else { "released" });
                let logical_key = Key::Unidentified(NativeKey::Unidentified);
                keys.write(KeyboardInput { key_code, logical_key, state, text: None, repeat: false, window });
            }
            Some(Press::Pad(press)) => match inputs.pad.filter(|p| gamepads.contains(*p)) {
                Some(pad) => match press {
                    PadPress::Button(button) => {
                        info!("script input: the test pad's {id} {}", if down { "pressed" } else { "released" });
                        let value = if down { 1.0 } else { 0.0 };
                        raw.write(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(pad, button, value)));
                    }
                    PadPress::Axis(axis, value) => {
                        info!("script input: the test pad's {axis:?} at {value} (frame {})", frame.0);
                        raw.write(RawGamepadEvent::Axis(RawGamepadAxisChangedEvent::new(pad, axis, value)));
                    }
                },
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn a_stick_step_is_the_test_pads_raw_axis_event() {
        let mut world = World::new();
        world.init_resource::<Messages<KeyboardInput>>();
        world.init_resource::<Messages<RawGamepadEvent>>();
        world.init_resource::<Messages<GamepadConnectionEvent>>();
        world.init_resource::<bevy::diagnostic::FrameCount>();
        let pad = world.spawn(Gamepad::default()).id();
        let mut inputs = ScriptInputs { pad: Some(pad), ..Default::default() };
        let steps = [
            ("pad:lx/0.5", true),
            ("pad:ry/-1", true),
            ("pad:a", true),
            ("pad:lx/2", true),
            ("pad:lx/NaN", true),
            ("pad:lx/inf", true),
            ("pad:lz/1", true),
            ("pad:lx", false),
            ("pad:ly/1", true),
        ];
        let over = inputs.take(steps.iter().map(|(id, down)| (id.to_string(), *down)).collect());
        assert!(over.is_empty());
        world.insert_resource(inputs);
        world.run_system_once(send).expect("send runs");
        let sent: Vec<String> = world
            .resource_mut::<Messages<RawGamepadEvent>>()
            .drain()
            .map(|e| match e {
                RawGamepadEvent::Axis(a) => format!("{:?} {}", a.axis, a.value),
                RawGamepadEvent::Button(b) => format!("{:?} {}", b.button, b.value),
                RawGamepadEvent::Connection(_) => "connection".into(),
            })
            .collect();
        assert_eq!(sent, ["LeftStickX 0.5", "RightStickY -1", "South 1", "LeftStickX 0", "LeftStickY 1"]);
        assert!(world.resource::<ScriptInputs>().pending.is_empty(), "nothing left waiting");
    }
}
