// Project Avalanche patch T31 (Engine/vendor/PATCHES.md): the gamepads the Windows backend reads through SDL 3 beside
// Windows.Gaming.Input (WGI): which they are, and how SDL's buttons, axes, rumble and battery become gilrs-core's.
// Kept apart from the backend (`platform/windows_wgi/sdl.rs`), which builds on Windows only, so that the tests run on
// every platform and without SDL. The numbers and names of SDL are SDL 3.4.20's.

use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::native_ev_codes as nec;
use crate::{AxisInfo, EvCode, PowerInfo};

/// A gamepad's USB vendor and product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Id {
    pub vendor: u16,
    pub product: u16,
}

const fn id(vendor: u16, product: u16) -> Id {
    Id { vendor, product }
}

const SONY: u16 = 0x054c;
const NINTENDO: u16 = 0x057e;
const HORI: u16 = 0x0f0d;
const PDP: u16 = 0x0e6f;

const JOY_CON_LEFT: Id = id(NINTENDO, 0x2006);
const JOY_CON_RIGHT: Id = id(NINTENDO, 0x2007);
/// SDL's own number for a left and a right Joy-Con it reads as one gamepad (`USB_PRODUCT_NINTENDO_SWITCH_JOYCON_PAIR`).
const JOY_CON_PAIR: Id = id(NINTENDO, 0x2008);
const SWITCH_PRO: Id = id(NINTENDO, 0x2009);
const JOY_CON_GRIP: Id = id(NINTENDO, 0x200e);

// Docs/research/controller-input.md "2026-12-30 — SDL3 reads the Sony and Nintendo pads on Windows"
// PORT(choice): on Windows these gamepads are read through SDL 3 and all others through Windows.Gaming.Input (WGI). WGI
// gives a gamepad that is no XInput pad as a raw controller: the axes and buttons its report descriptor names, and no
// rumble. Two families change their report, and then nothing the descriptor names moves: over Bluetooth Sony's pads
// send report 0x31 (DualSense) or 0x11 (DualShock 4), vendor bytes to the descriptor, once any program has read a
// feature report or sent an effect, until they are switched off; Nintendo's Switch pads send 0x30 in place of the
// simple 0x3F while a program holds them, and by USB nothing before a handshake (80 02 …). SDL 3.4.20's HIDAPI
// drivers for PlayStation 4, PlayStation 5, Switch, Joy-Con and Nintendo's classic pads read every one of these reports
// and drive the motors. Both connections of a pad go one way, since the product is the same. From those drivers'
// tables (src/joystick/controller_list.h) the list takes the makers' own pads and the wireless pads of others that
// speak Nintendo's protocol. Left with WGI: wired Switch pads that only send one described report
// (`k_eControllerType_SwitchInputOnlyController`); other makers' PlayStation pads (no change of report known); 8BitDo
// and Flydigi (their XInput or described report is what WGI reads while no other program takes them over); pads of
// vendor and product 0; Nintendo's Switch 2 pads (SDL needs libusb for them, which is not built in). The console read
// its own pads (XInput) only.
/// The gamepads SDL reads, by the vendor and product Windows gives them.
pub(crate) const PADS: [Id; 19] = [
    id(SONY, 0x05c4), // DualShock 4
    id(SONY, 0x09cc), // DualShock 4, second model
    id(SONY, 0x05c5), // a DualShock 4 in a STRIKEPAD grip
    id(SONY, 0x0ba0), // DualShock 4, Sony's wireless adaptor
    id(SONY, 0x0ce6), // DualSense
    id(SONY, 0x0df2), // DualSense Edge
    id(SONY, 0x0e5f), // PlayStation 5 Access Controller
    SWITCH_PRO,
    JOY_CON_LEFT,
    JOY_CON_RIGHT, // also the NES controllers of Nintendo Switch Online
    JOY_CON_PAIR,
    JOY_CON_GRIP,         // the charging grip
    id(NINTENDO, 0x2017), // SNES controller, Nintendo Switch Online
    id(NINTENDO, 0x2019), // N64 controller, Nintendo Switch Online
    id(NINTENDO, 0x201e), // SEGA Mega Drive controller, Nintendo Switch Online
    id(HORI, 0x00f6),     // HORI Wireless Switch Pad
    id(PDP, 0x0186),      // PDP Afterglow Wireless and later wireless pads
    id(PDP, 0x018b),      // PDP Afterglow Wave Wireless
    id(PDP, 0x018c),      // PDP REALMz Wireless
];

/// The gamepads of [`PADS`] that `excluded` does not name (gilrs' rules of patch T26: the pads Steam reads itself).
pub(crate) fn listed(excluded: &dyn Fn(u16, u16) -> bool) -> Vec<Id> {
    PADS.into_iter().filter(|pad| !excluded(pad.vendor, pad.product)).collect()
}

/// `pads` as SDL reads a list of devices (`SDL_LoadVIDPIDListFromHint`, src/joystick/SDL_joystick.c:3876-3915).
pub(crate) fn device_list(pads: &[Id]) -> String {
    let entries: Vec<String> = pads.iter().map(|p| format!("0x{:04x}/0x{:04x}", p.vendor, p.product)).collect();
    entries.join(",")
}

/// The vendor and product in a Windows HID path, which names them "vid_054c&pid_0ce6" (USB), "_vid&0002054c_pid&0ce6"
/// (Bluetooth, the number's source before the vendor) or "_vid&02057e_pid&2009" (Bluetooth LE).
fn id_of_path(path: &str) -> Option<Id> {
    let path = path.to_ascii_lowercase();
    let number = |key: &str| {
        let rest = &path[path.find(key)? + key.len()..];
        let digits = rest.strip_prefix(['_', '&'])?;
        let end = digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len());
        let last = digits.get(end.checked_sub(4)?..end)?;
        u16::from_str_radix(last, 16).ok()
    };
    Some(id(number("vid")?, number("pid")?))
}

/// The vendors and products under which WGI may show a gamepad SDL has opened: the one SDL gives (its drivers name a
/// pad by what it answers: a Kinvoca Joy-Con that calls itself a Switch Pro becomes a Joy-Con), the one in its path,
/// and for a pair of Joy-Cons, whose path is SDL's own, every number a Joy-Con comes under.
pub(crate) fn ids_of(vendor: u16, product: u16, path: Option<&str>) -> Vec<Id> {
    let mut ids = vec![id(vendor, product)];
    ids.extend(path.and_then(id_of_path));
    if ids[0] == JOY_CON_PAIR {
        ids.extend([JOY_CON_LEFT, JOY_CON_RIGHT, SWITCH_PRO, JOY_CON_GRIP]);
    }
    ids
}

/// SDL's gamepad buttons (`SDL_GamepadButton`) and the codes gilrs' default mapping reads them by: by place, as SDL
/// names them (south is the lower face button: B on a Nintendo pad). SDL's further buttons (the touchpad's, paddles,
/// the microphone's, capture) have no gilrs name and are not reported.
pub(crate) const BUTTONS: [(u8, EvCode); 15] = [
    (0, nec::BTN_SOUTH),
    (1, nec::BTN_EAST),
    (2, nec::BTN_WEST),
    (3, nec::BTN_NORTH),
    (4, nec::BTN_SELECT),
    (5, nec::BTN_MODE),
    (6, nec::BTN_START),
    (7, nec::BTN_LTHUMB),
    (8, nec::BTN_RTHUMB),
    (9, nec::BTN_LT),
    (10, nec::BTN_RT),
    (11, nec::BTN_DPAD_UP),
    (12, nec::BTN_DPAD_DOWN),
    (13, nec::BTN_DPAD_LEFT),
    (14, nec::BTN_DPAD_RIGHT),
];

/// SDL's gamepad axes (`SDL_GamepadAxis`) and gilrs' codes. Both have a stick's Y pointing down (`IS_Y_AXIS_REVERSED`).
pub(crate) const AXES: [(u8, EvCode); 6] = [
    (0, nec::AXIS_LSTICKX),
    (1, nec::AXIS_LSTICKY),
    (2, nec::AXIS_RSTICKX),
    (3, nec::AXIS_RSTICKY),
    (4, nec::AXIS_LT2),
    (5, nec::AXIS_RT2),
];

pub(crate) fn button(button: u8) -> Option<EvCode> {
    BUTTONS.iter().find(|(sdl, _)| *sdl == button).map(|(_, code)| *code)
}

pub(crate) fn axis(axis: u8) -> Option<EvCode> {
    AXES.iter().find(|(sdl, _)| *sdl == axis).map(|(_, code)| *code)
}

/// An SDL gamepad's axis values: a stick's 16 bits, a trigger from 0.
pub(crate) fn axis_info(code: EvCode) -> Option<&'static AxisInfo> {
    if code == nec::AXIS_LT2 || code == nec::AXIS_RT2 {
        Some(&AxisInfo { min: 0, max: i16::MAX as i32, deadzone: None })
    } else if AXES.iter().any(|(_, axis)| *axis == code) {
        Some(&AxisInfo { min: i16::MIN as i32, max: i16::MAX as i32, deadzone: None })
    } else {
        None
    }
}

/// SDL's battery states (`SDL_PowerState`) with its percentage (−1: not known) as gilrs-core's.
pub(crate) fn power(state: i32, percent: i32) -> PowerInfo {
    let level = u8::try_from(percent).ok().filter(|p| *p <= 100);
    match (state, level) {
        (1, Some(level)) => PowerInfo::Discharging(level), // SDL_POWERSTATE_ON_BATTERY
        (2, _) => PowerInfo::Wired,                        // SDL_POWERSTATE_NO_BATTERY
        (3, Some(level)) => PowerInfo::Charging(level),    // SDL_POWERSTATE_CHARGING
        (4, _) => PowerInfo::Charged,                      // SDL_POWERSTATE_CHARGED
        _ => PowerInfo::Unknown,
    }
}

/// What the motors shall do: SDL's low-frequency motor is the strong one (left), its high-frequency motor the weak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rumble {
    pub strong: u16,
    pub weak: u16,
    /// After this time without another request the motors stop.
    pub milliseconds: u32,
}

/// A gamepad SDL has opened, shared by the thread that reads it, the backend's list and the force feedback.
pub(crate) struct Pad {
    /// SDL's number for this connection (`SDL_JoystickID`): never used again while SDL runs.
    pub instance: u32,
    /// What the same gamepad has again when it comes back: its serial number, else its path.
    pub key: String,
    pub name: String,
    pub id: Id,
    pub rumbles: bool,
    /// The last request the reading thread has not taken yet: only the newest counts.
    motors: Mutex<Option<Rumble>>,
    power: Mutex<PowerInfo>,
}

/// Without the key: gilrs writes its force-feedback devices to the log, and a serial number is the player's own.
impl fmt::Debug for Pad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Pad { instance, name, id, rumbles, .. } = self;
        let mut shown = f.debug_struct("Pad");
        shown.field("instance", instance).field("name", name).field("id", id).field("rumbles", rumbles);
        shown.finish_non_exhaustive()
    }
}

impl Pad {
    pub(crate) fn new(instance: u32, key: String, name: String, id: Id, rumbles: bool) -> Self {
        Pad { instance, key, name, id, rumbles, motors: Mutex::new(None), power: Mutex::new(PowerInfo::Unknown) }
    }

    pub(crate) fn rumble(&self, strong: u16, weak: u16, duration: Duration) {
        // (SDL reads 0 as "until the next request")
        let milliseconds = u32::try_from(duration.as_millis()).unwrap_or(u32::MAX).max(1);
        *self.motors.lock().unwrap_or_else(PoisonError::into_inner) = Some(Rumble { strong, weak, milliseconds });
    }

    pub(crate) fn take_rumble(&self) -> Option<Rumble> {
        self.motors.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub(crate) fn set_power(&self, power: PowerInfo) {
        *self.power.lock().unwrap_or_else(PoisonError::into_inner) = power;
    }

    pub(crate) fn power(&self) -> PowerInfo {
        *self.power.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Which of `pads` (the backend's, connected or not) `pad` is: this connection's, else the same gamepad's last one, so
/// that a gamepad that comes back keeps its number. Two connected gamepads never share an entry, whatever their serial
/// numbers say.
pub(crate) fn position<'a>(pads: impl IntoIterator<Item = Option<(&'a Pad, bool)>>, pad: &Pad) -> Option<usize> {
    let mut back = None;
    for (i, known) in pads.into_iter().enumerate() {
        let Some((known, connected)) = known else { continue };
        if known.instance == pad.instance {
            return Some(i);
        }
        if back.is_none() && !connected && known.id == pad.id && known.key == pad.key {
            back = Some(i);
        }
    }
    back
}

#[cfg(test)]
#[path = "sdl_pads_tests.rs"]
mod tests;
