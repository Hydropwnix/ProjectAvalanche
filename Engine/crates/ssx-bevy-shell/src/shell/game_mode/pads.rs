use bevy::input::gamepad::{GamepadInput, GamepadSettings};
use bevy::prelude::*;
use ssx_bevy_core::world_bridge::ScriptPad;
use ssx_ui::game::input::PADS;
use ssx_ui::game::input::reader::{ButtonFrame, DeviceFrame};

use super::GameUiRes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardStart {
    Menus,
    Level,
}

// PORT(choice): a PC keyboard map (Enter START in the menus, Escape START in a level, Space A, Backspace B, X, Y,
// arrows D-pad, Q / E bumpers, Z / C and Page Up / Page Down triggers — the lists' paging —, V Back, W / A / S / D the
// left stick), read as a pad device of its own; F is the right stick's click while a screen with a search is up (the
// server browser, a package's list) and on the HUD layout screen (its fine or coarse step); the console reads pads
// only.
pub fn keyboard_frame(keys: &ButtonInput<KeyCode>, start: KeyboardStart, search: bool) -> DeviceFrame {
    use ssx_ui::game::input::reader as r;
    let start_key = match start {
        KeyboardStart::Menus => KeyCode::Enter,
        KeyboardStart::Level => KeyCode::Escape,
    };
    let map = [
        (start_key, r::START),
        (KeyCode::Space, r::A),
        (KeyCode::Backspace, r::B),
        (KeyCode::KeyY, r::Y),
        (KeyCode::KeyX, r::X),
        (KeyCode::ArrowUp, r::DPAD_UP),
        (KeyCode::ArrowDown, r::DPAD_DOWN),
        (KeyCode::ArrowLeft, r::DPAD_LEFT),
        (KeyCode::ArrowRight, r::DPAD_RIGHT),
        (KeyCode::KeyQ, r::LEFT_SHOULDER),
        (KeyCode::KeyE, r::RIGHT_SHOULDER),
        (KeyCode::KeyZ, r::LEFT_TRIGGER),
        (KeyCode::KeyC, r::RIGHT_TRIGGER),
        (KeyCode::PageUp, r::LEFT_TRIGGER),
        (KeyCode::PageDown, r::RIGHT_TRIGGER),
        (KeyCode::KeyV, r::BACK),
    ];
    let mut f = DeviceFrame::default();
    let mut key = |k: KeyCode, slot: usize| {
        let b = &mut f.buttons[slot];
        b.held |= keys.pressed(k);
        b.pressed |= keys.just_pressed(k);
        b.released |= keys.just_released(k);
    };
    for (k, slot) in map {
        key(k, slot);
    }
    if search {
        key(KeyCode::KeyF, r::RIGHT_STICK_CLICK);
    }
    let held = |k: KeyCode| if keys.pressed(k) { 1.0 } else { 0.0 };
    f.sticks[0] = held(KeyCode::KeyD) - held(KeyCode::KeyA);
    f.sticks[1] = held(KeyCode::KeyW) - held(KeyCode::KeyS);
    f
}

pub fn pad_frame(pad: &Gamepad) -> DeviceFrame {
    use ssx_ui::game::input::reader as r;
    let map = [
        (GamepadButton::DPadLeft, r::DPAD_LEFT),
        (GamepadButton::DPadUp, r::DPAD_UP),
        (GamepadButton::DPadRight, r::DPAD_RIGHT),
        (GamepadButton::DPadDown, r::DPAD_DOWN),
        (GamepadButton::West, r::X),
        (GamepadButton::North, r::Y),
        (GamepadButton::East, r::B),
        (GamepadButton::South, r::A),
        (GamepadButton::Select, r::BACK),
        (GamepadButton::Start, r::START),
        (GamepadButton::LeftTrigger, r::LEFT_SHOULDER),
        (GamepadButton::RightTrigger, r::RIGHT_SHOULDER),
        (GamepadButton::LeftThumb, r::LEFT_STICK_CLICK),
        (GamepadButton::RightThumb, r::RIGHT_STICK_CLICK),
    ];
    let mut f = DeviceFrame::default();
    for (g, slot) in map {
        f.buttons[slot] =
            ButtonFrame { held: pad.pressed(g), pressed: pad.just_pressed(g), released: pad.just_released(g) };
    }
    let value = |b: GamepadButton| pad.get(b).unwrap_or(0.0);
    f.triggers = Some([value(GamepadButton::LeftTrigger2), value(GamepadButton::RightTrigger2)]);
    let axis = |a: GamepadAxis| pad.get(a).unwrap_or(0.0);
    f.sticks = [
        axis(GamepadAxis::LeftStickX),
        axis(GamepadAxis::LeftStickY),
        axis(GamepadAxis::RightStickX),
        axis(GamepadAxis::RightStickY),
    ];
    f
}

pub fn input_frames(
    ui: &mut ssx_ui::game::GameUi,
    keys: &ButtonInput<KeyCode>,
    pads: &Query<(Entity, &Gamepad)>,
    slots: &PadSlots,
    start: KeyboardStart,
    capture: &mut super::MenuCapture,
) {
    for (entity, pad) in pads {
        if let Some(device) = slots.device(entity) {
            ui.input_frame(device, capture.device_frame(usize::from(device), pad_frame(pad), start));
        }
    }
    let search = ui.browser_active() || ui.mod_menu_search() || ui.hud_editor_open();
    let keyboard = if ui.text_focused() { DeviceFrame::default() } else { keyboard_frame(keys, start, search) };
    let device = ssx_ui::game::input::KEYBOARD_DEVICE;
    ui.input_frame(device, capture.device_frame(usize::from(device), keyboard, start));
}

type PadQuery<'w, 's> = Query<'w, 's, (Entity, Has<Gamepad>, Has<ScriptPad>), With<GamepadSettings>>;

#[derive(Resource, Default)]
pub struct PadSlots {
    slots: [Option<Entity>; PADS],
    reported: [bool; PADS],
    synced: bool,
    script_pad: bool,
    focus_follows: bool,
    focus_armed: bool,
}

impl PadSlots {
    pub(super) fn new(script_pad: bool, focus_follows: bool) -> Self {
        Self { script_pad, focus_follows, ..Default::default() }
    }

    pub fn device(&self, pad: Entity) -> Option<u8> {
        self.slots.iter().position(|s| *s == Some(pad)).map(|d| d as u8)
    }

    // PORT(choice): a new pad takes the lowest free device and a returning one its old device; the console has its user
    // indices.
    fn update(&mut self, pads: &PadQuery) -> Vec<(usize, bool)> {
        let gamepads: Vec<(Entity, bool, bool)> = pads.iter().collect();
        self.update_with(&gamepads)
    }

    fn update_with(&mut self, gamepads: &[(Entity, bool, bool)]) -> Vec<(usize, bool)> {
        let first = usize::from(self.script_pad);
        let connected = |e: Option<Entity>| e.is_some_and(|e| gamepads.iter().any(|&(g, c, _)| g == e && c));
        for &(e, c, script) in gamepads {
            if !c || self.slots.contains(&Some(e)) {
                continue;
            }
            if script && self.script_pad {
                info!("shell: gamepad {e} is the scripts' pad, device 0");
                self.slots[0] = Some(e);
                continue;
            }
            if let Some(d) = (first..PADS).find(|&d| !connected(self.slots[d])) {
                info!("shell: gamepad {e} is pad device {d}");
                self.slots[d] = Some(e);
            }
        }
        let mut changes = Vec::new();
        for d in first..PADS {
            let c = connected(self.slots[d]);
            if c != self.reported[d] || !self.synced {
                self.reported[d] = c;
                changes.push((d, c));
            }
        }
        changes
    }
}

// PORT(choice): the window's focus stands for the console's system UI (`XN_SYS_UI`, `fe::pads::system_ui`).
// PORT(choice): a start on the keyboard leaves every gamepad live; the console reads pads only.
pub fn pads_frame(
    mut slots: ResMut<PadSlots>,
    gamepads: PadQuery,
    mut states: Query<(Entity, &mut Gamepad)>,
    mut focus: MessageReader<bevy::window::WindowFocused>,
    mut ui: ResMut<GameUiRes>,
) {
    let changes = slots.update(&gamepads);
    let first_sync = !std::mem::replace(&mut slots.synced, true);
    for (d, c) in changes {
        if first_sync {
            if let Some(fe) = ui.fe.as_mut() {
                fe.pads.connected[d] = c;
            }
        } else {
            info!("shell: pad device {d} {}", if c { "connected" } else { "disconnected" });
            ui.pad_connection(d, c);
        }
    }
    for ev in focus.read() {
        slots.focus_armed |= ev.focused;
        if slots.focus_follows && slots.focus_armed {
            info!(
                "shell: the window {} the focus: the system UI {}",
                if ev.focused { "has" } else { "lost" },
                if ev.focused { "closes" } else { "opens" }
            );
            ui.system_ui(!ev.focused);
        }
    }
    if let Some(active) = ui.active_pad() {
        for (e, mut pad) in &mut states {
            if slots.device(e) != Some(active as u8) {
                pad.digital_mut().reset_all();
                let axes: Vec<GamepadInput> = pad.analog().all_axes().copied().collect();
                for a in axes {
                    pad.analog_mut().set(a, 0.0);
                }
            }
        }
    }
}

// PORT(choice): every gamepad while the keyboard (the PC's) is signed in; none while the window has lost the focus
// (outside a test run, as the system UI) or the exit waits, so a motor never runs behind the player's back. The
// console's simulation module sends to `1 << USER_controllerid` (0x82AB2DE8), its signed-in pad, and the guide button's
// pause stops the posts.
pub(super) fn rumble_target(
    slots: Res<PadSlots>,
    ui: Res<GameUiRes>,
    shell: Res<super::Shell>,
    gamepads: Query<Entity, ssx_bevy_world::ride::rumble::RealPad>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut target: ResMut<ssx_bevy_world::ride::rumble::RumbleTarget>,
) {
    use ssx_bevy_world::ride::rumble::RumbleTarget;
    let focused = !slots.focus_follows || window.iter().all(|w| w.focused);
    let next = if shell.exiting.is_some() || !focused {
        RumbleTarget::Pads(Vec::new())
    } else if slots.script_pad {
        RumbleTarget::Unattended
    } else {
        RumbleTarget::Pads(match ui.active_pad() {
            None => gamepads.iter().collect(),
            Some(d) => slots.slots.get(d).copied().flatten().filter(|e| gamepads.contains(*e)).into_iter().collect(),
        })
    };
    if *target != next {
        *target = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gamepad_takes_the_lowest_free_device_and_its_own_again() {
        let (a, b, c) =
            (Entity::from_raw_u32(10).unwrap(), Entity::from_raw_u32(11).unwrap(), Entity::from_raw_u32(12).unwrap());
        let mut s = PadSlots::default();
        assert_eq!(s.update_with(&[]), vec![(0, false), (1, false), (2, false), (3, false)]);
        s.synced = true;
        assert_eq!(s.update_with(&[(a, true, false), (b, true, false)]), vec![(0, true), (1, true)]);
        assert_eq!(s.device(b), Some(1));
        assert_eq!(s.update_with(&[(a, false, false), (b, true, false)]), vec![(0, false)]);
        assert_eq!(s.update_with(&[(a, true, false), (b, true, false)]), vec![(0, true)]);
        assert_eq!(s.device(a), Some(0));
        assert_eq!(s.update_with(&[(a, false, false), (b, true, false), (c, true, false)]), vec![]);
        assert_eq!(s.device(c), Some(0));
        let mut t = PadSlots { script_pad: true, synced: true, ..Default::default() };
        assert_eq!(t.update_with(&[(a, true, false)]), vec![(1, true)]);
        assert_eq!(t.device(a), Some(1));
    }

    #[test]
    fn the_scripts_gamepad_is_device_zero_in_a_test_run() {
        let (a, p) = (Entity::from_raw_u32(10).unwrap(), Entity::from_raw_u32(11).unwrap());
        let mut t = PadSlots { script_pad: true, synced: true, ..Default::default() };
        assert_eq!(t.update_with(&[(a, true, false), (p, true, true)]), vec![(1, true)]);
        assert_eq!((t.device(p), t.device(a)), (Some(0), Some(1)));
        let mut s = PadSlots { synced: true, ..Default::default() };
        assert_eq!(s.update_with(&[(p, true, true)]), vec![(0, true)]);
    }

    use bevy::input::gamepad::{
        GamepadConnection, GamepadConnectionEvent, RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent,
        RawGamepadEvent,
    };
    use ssx_ui::game::input::reader as r;

    fn pads_app(offered: &[(Option<u16>, Option<u16>)]) -> (App, Vec<Entity>) {
        let mut app = App::new();
        app.add_plugins(bevy::input::InputPlugin);
        let ids: Vec<Entity> = offered.iter().map(|_| app.world_mut().spawn_empty().id()).collect();
        for (&id, &(vendor_id, product_id)) in ids.iter().zip(offered) {
            let connection = GamepadConnection::Connected { name: "pad".into(), vendor_id, product_id };
            app.world_mut().write_message(GamepadConnectionEvent::new(id, connection));
        }
        app.update();
        (app, ids)
    }

    fn button(app: &mut App, id: Entity, b: GamepadButton, value: f32) {
        let event = RawGamepadButtonChangedEvent::new(id, b, value);
        app.world_mut().write_message(RawGamepadEvent::Button(event));
    }

    fn frames(app: &mut App) -> Vec<DeviceFrame> {
        use bevy::ecs::system::RunSystemOnce;
        app.world_mut()
            .run_system_once(|pads: Query<(Entity, &Gamepad)>| {
                let mut f: Vec<(Entity, DeviceFrame)> = pads.iter().map(|(e, p)| (e, pad_frame(p))).collect();
                f.sort_by_key(|(e, _)| *e);
                f.into_iter().map(|(_, f)| f).collect::<Vec<_>>()
            })
            .expect("the pads' frames")
    }

    #[test]
    fn a_pads_frame_has_its_buttons_triggers_and_sticks() {
        let (mut app, ids) = pads_app(&[(None, None)]);
        let id = ids[0];
        button(&mut app, id, GamepadButton::West, 1.0);
        button(&mut app, id, GamepadButton::LeftTrigger2, 0.3);
        let axis = RawGamepadAxisChangedEvent::new(id, GamepadAxis::LeftStickX, 0.9);
        app.world_mut().write_message(RawGamepadEvent::Axis(axis));
        app.update();
        let f = frames(&mut app)[0];
        assert_eq!(f.buttons[r::X], ButtonFrame { held: true, pressed: true, released: false });
        assert_eq!(f.buttons[r::Y], ButtonFrame::default());
        assert_eq!(f.triggers, Some([0.3, 0.0]));
        assert_eq!(f.sticks[0], 0.9);
    }

    #[test]
    fn a_tap_within_one_frame_shows_its_press_and_release() {
        use bevy::input::ButtonState;
        use bevy::input::keyboard::{Key, KeyboardInput};
        let (mut app, ids) = pads_app(&[(None, None)]);
        let window = app.world_mut().spawn_empty().id();
        for (value, state) in [(1.0, ButtonState::Pressed), (0.0, ButtonState::Released)] {
            button(&mut app, ids[0], GamepadButton::South, value);
            let (key_code, logical_key, text, repeat) = (KeyCode::ArrowDown, Key::ArrowDown, None, false);
            app.world_mut().write_message(KeyboardInput { key_code, logical_key, state, text, repeat, window });
        }
        app.update();
        let tap = ButtonFrame { held: false, pressed: true, released: true };
        assert_eq!(frames(&mut app)[0].buttons[r::A], tap);
        let keys = app.world().resource::<ButtonInput<KeyCode>>();
        assert_eq!(keyboard_frame(keys, KeyboardStart::Menus, false).buttons[r::DPAD_DOWN], tap);
    }

    #[test]
    fn a_tap_through_steams_virtual_pad_alone_is_one_devices() {
        let tap = |offered: &[(Option<u16>, Option<u16>)]| {
            let (mut app, ids) = pads_app(offered);
            for &id in &ids {
                for (b, value) in [
                    (GamepadButton::LeftTrigger2, 0.0),
                    (GamepadButton::RightTrigger2, 0.0),
                    (GamepadButton::South, 1.0),
                    (GamepadButton::South, 0.0),
                ] {
                    button(&mut app, id, b, value);
                }
            }
            app.update();
            frames(&mut app)
        };
        let (steam, dualsense) = ((Some(0x28de), Some(0x11ff)), (Some(0x054c), Some(0x0ce6)));
        let tapped = ButtonFrame { held: false, pressed: true, released: true };
        let both = tap(&[steam, dualsense]);
        assert_eq!(both.iter().map(|f| f.buttons[r::A]).collect::<Vec<_>>(), [tapped, tapped], "two devices");
        let alone = tap(&[steam]);
        assert_eq!(alone.iter().map(|f| f.buttons[r::A]).collect::<Vec<_>>(), [tapped], "Steam's pad alone");
        assert_eq!(alone[0].triggers, Some([0.0, 0.0]), "the triggers at rest are released");
    }

    #[test]
    fn the_keyboards_start_search_and_stick() {
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::Escape);
        keys.press(KeyCode::KeyF);
        keys.press(KeyCode::KeyW);
        keys.press(KeyCode::KeyA);
        let held = ButtonFrame { held: true, pressed: true, released: false };
        let menus = keyboard_frame(&keys, KeyboardStart::Menus, false);
        assert_eq!(
            (menus.buttons[r::START], menus.buttons[r::RIGHT_STICK_CLICK]),
            (ButtonFrame::default(), ButtonFrame::default())
        );
        assert_eq!(menus.sticks, [-1.0, 1.0, 0.0, 0.0]);
        let level = keyboard_frame(&keys, KeyboardStart::Level, true);
        assert_eq!((level.buttons[r::START], level.buttons[r::RIGHT_STICK_CLICK]), (held, held));
        keys.press(KeyCode::Enter);
        assert_eq!(keyboard_frame(&keys, KeyboardStart::Menus, false).buttons[r::START], held);
        assert_eq!(keyboard_frame(&keys, KeyboardStart::Menus, false).triggers, None, "its triggers are keys");
    }
}
