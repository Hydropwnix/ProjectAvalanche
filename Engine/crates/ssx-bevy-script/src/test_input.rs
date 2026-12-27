//! `--script` / `--level-script`'s `down=<key id>` and `up=<key id>` (a test option of the game, no game behaviour;
//! `Docs/architecture/game-shell.md` §13): a key of the game's key table (`level2::ui::keys`, e.g. `num_7`) or Escape
//! (`escape`: it cancels a reading, so the table has none) pressed or released, handed to Bevy's input at the next
//! frame's start as the window system hands a key's events — so what reads the keyboard (the packages' actions, the
//! readings of a binding or a menu key) reads it as a player's key; a pad button's id (`pad:ls`) is the test pad's: the
//! scripts' pad (`ScriptPad`, the player's pad device 0 in a test run), connected at the first such step and driven
//! from the frame after through Bevy's raw gamepad events, as a pad's backend sends them. The mouse's buttons
//! (`mouse:left`, `mouse:right`, `mouse:middle`) are pressed and released, and its wheel turned a notch at a press
//! (`down=wheel:up` away from the player, `down=wheel:down` toward; an `up=` of it is nothing), through Bevy's mouse
//! messages as the window system hands them (round modmenukeys1: what reads the pointer, a placement's wheel and drag
//! among it, reads them as a player's; the pointer's place is the script's `wmove`). A stick of the test pad
//! (`down=pad:lx/<v>` … `pad:ry`, `v` in -1…1; `up=pad:lx` back to 0; `ssx_ui::game::fe::host::axis_input`) moves
//! through Bevy's raw axis events, as a pad's backend sends a stick's (round modreads1: what reads the sticks,
//! `ui.getPad`'s among it, reads them as a player's pad, through Bevy's dead and live zones).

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
use ssx_bevy_shell::game_mode::{MAX_SCRIPT_INPUTS, ScriptInputs};
use ssx_ui::game::fe::host::{PadAxis, axis_input};

/// What a key or pad step names: a key (the game's key table, Escape) or the test pad's input.
enum Press {
    Key(KeyCode),
    Pad(PadPress),
}

/// The test pad's input a step names: one of its buttons or a stick's axis and value.
enum PadPress {
    Button(GamepadButton),
    Axis(GamepadAxis, f32),
}

/// Bevy's axis of a stick step's (x right, y up, as a pad's backend reports them).
fn bevy_axis(axis: PadAxis) -> GamepadAxis {
    match axis {
        PadAxis::LeftX => GamepadAxis::LeftStickX,
        PadAxis::LeftY => GamepadAxis::LeftStickY,
        PadAxis::RightX => GamepadAxis::RightStickX,
        PadAxis::RightY => GamepadAxis::RightStickY,
    }
}

/// Bevy's input messages the steps are written as; absent without Bevy's input plugin (a headless app), where the
/// steps are then not taken, and said.
#[derive(SystemParam)]
pub(super) struct InputMessages<'w> {
    keys: Option<ResMut<'w, Messages<KeyboardInput>>>,
    raw: Option<ResMut<'w, Messages<RawGamepadEvent>>>,
    connect: Option<ResMut<'w, Messages<GamepadConnectionEvent>>>,
    // round modmenukeys1
    mouse: Option<ResMut<'w, Messages<MouseButtonInput>>>,
    wheel: Option<ResMut<'w, Messages<MouseWheel>>>,
}

/// A mouse step's button or notch: `mouse:<button>` or `wheel:<up|down>`.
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

/// Before Bevy's input systems: the waiting keys as the window's key events; the test pad connected at its first
/// button or stick, its buttons and sticks sent once Bevy has made it a gamepad (the steps after one waiting for that
/// keep their order).
pub(super) fn send(
    mut inputs: ResMut<ScriptInputs>,
    level: Option<ResMut<ssx_bevy_shell::shell::game_level::LevelGame>>,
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
            warn!("script input: {} level script steps not taken (at most {MAX_SCRIPT_INPUTS} wait)", over.len());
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
        // (round modmenukeys1) the mouse's buttons and wheel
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
        // (round modreads1) a stick of the test pad: its value on a press, 0 on a release (`up=pad:lx`)
        let axis = match axis_input(&id) {
            Some(Ok((axis, value))) => Some((bevy_axis(axis), if down { value } else { 0.0 })),
            Some(Err(e)) => {
                warn!("script input: {id}: {e:#}; not taken");
                continue;
            }
            None => None,
        };
        // (Escape is no key of the table: no reading takes it, it cancels one)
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
                        let pad = commands.spawn((Name::new("test pad"), ssx_bevy_core::world_bridge::ScriptPad)).id();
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

    /// Premise: a stick step moves the test pad's axis by Bevy's raw axis event, its `up=` back to 0, in the steps'
    /// order with the buttons; a value the script's parser would refuse (past ±1, not finite, no number) or an axis
    /// of no stick is not taken and sends nothing.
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
