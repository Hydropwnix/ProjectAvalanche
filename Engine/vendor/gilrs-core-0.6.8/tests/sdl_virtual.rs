//! Project Avalanche patch T31 (`Engine/vendor/PATCHES.md`): the Windows backend with gamepads of SDL's virtual driver:
//! no device is opened but what the machine has (run it where that is none: under Wine in a namespace without
//! `/dev/input` and hidraw). SDL's HIDAPI drivers themselves need a real gamepad.
#![cfg(all(target_os = "windows", feature = "wgi"))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use gilrs_core::native_ev_codes as nec;
use gilrs_core::{Event, EventType, Gilrs};
use gilrs_core_sdl::sys::*;

const SONY: u16 = 0x054c;
const DUALSENSE: u16 = 0x0ce6;
/// Nothing more comes within this time.
const QUIET: Duration = Duration::from_millis(300);

/// The last words the virtual gamepad's motors got (low frequency << 16 | high frequency) and how often.
static MOTORS: AtomicU32 = AtomicU32::new(0);
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Lines;

impl log::Log for Lines {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        LINES.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{} {}", record.level(), record.args()));
    }
    fn flush(&self) {}
}

/// SDL runs once in a process: one test at a time. The log starts empty.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let guard = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = log::set_logger(&Lines);
    log::set_max_level(log::LevelFilter::Debug);
    LINES.lock().unwrap_or_else(PoisonError::into_inner).clear();
    MOTORS.store(0, Ordering::SeqCst);
    guard
}

fn logged(what: &str) -> usize {
    LINES.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|l| l.contains(what)).count()
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: not within 20 s; {LINES:#?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

unsafe extern "C" fn rumble(_: *mut c_void, low: u16, high: u16) -> bool {
    MOTORS.store(u32::from(low) << 16 | u32::from(high), Ordering::SeqCst);
    true
}

/// A gamepad of SDL's virtual driver, there while this value is.
struct Virtual(SDL_JoystickID);

impl Virtual {
    fn attach(name: &'static CStr, vendor: u16, product: u16) -> Self {
        wait("SDL's start", || unsafe { SDL_WasInit(SDL_INIT_GAMEPAD).0 != 0 } && logged("reads these gamepads") > 0);
        let mut description: SDL_VirtualJoystickDesc = unsafe { std::mem::zeroed() };
        description.version = size_of::<SDL_VirtualJoystickDesc>() as u32;
        description.r#type = SDL_JOYSTICK_TYPE_GAMEPAD.0 as u16;
        (description.vendor_id, description.product_id) = (vendor, product);
        (description.naxes, description.nbuttons) = (6, 21);
        description.name = name.as_ptr();
        description.Rumble = Some(rumble);
        let id = unsafe { SDL_AttachVirtualJoystick(&description) };
        assert_ne!(id.0, 0, "{:?}", unsafe { CStr::from_ptr(SDL_GetError()) });
        Virtual(id)
    }

    /// The backend has it open.
    fn joystick(&self) -> *mut SDL_Joystick {
        let joystick = unsafe { SDL_GetJoystickFromID(self.0) };
        assert!(!joystick.is_null());
        joystick
    }

    fn button(&self, button: SDL_GamepadButton, down: bool) {
        assert!(unsafe { SDL_SetJoystickVirtualButton(self.joystick(), button.0, down) });
    }

    fn axis(&self, axis: SDL_GamepadAxis, value: i16) {
        assert!(unsafe { SDL_SetJoystickVirtualAxis(self.joystick(), axis.0, value) });
    }

    fn detach(self) {
        assert!(unsafe { SDL_DetachVirtualJoystick(self.0) });
    }
}

fn next(gilrs: &mut Gilrs) -> Event {
    let event = gilrs.next_event_blocking(Some(Duration::from_secs(20)));
    event.unwrap_or_else(|| panic!("no event within 20 s; {LINES:#?}"))
}

fn quiet(gilrs: &mut Gilrs) {
    if let Some(event) = gilrs.next_event_blocking(Some(QUIET)) {
        panic!("{event:?}; {LINES:#?}");
    }
}

#[test]
fn a_dualsense_is_read_and_rumbles_through_sdl() {
    let _alone = alone();
    let mut gilrs = Gilrs::new().expect("the backend");
    let pad = Virtual::attach(c"Test DualSense", SONY, DUALSENSE);
    let connected = next(&mut gilrs);
    assert_eq!(connected.event, EventType::Connected);
    let id = connected.id;
    let gamepad = gilrs.gamepad(id).expect("its entry");
    assert_eq!((gamepad.name(), gamepad.is_connected()), ("Test DualSense", true));
    assert_eq!((gamepad.vendor_id(), gamepad.product_id()), (Some(SONY), Some(DUALSENSE)));
    assert_eq!(gamepad.uuid(), [0; 16]);
    assert_eq!((gamepad.buttons().len(), gamepad.axes().len()), (15, 6));
    assert!(gamepad.is_ff_supported());
    assert_eq!(gamepad.axis_info(nec::AXIS_LT2).map(|a| (a.min, a.max)), Some((0, 32767)));
    assert_eq!(logged("Test DualSense (054c:0ce6): read with SDL 3.4.20 (HIDAPI, type ps5"), 1, "{LINES:#?}");

    pad.button(SDL_GAMEPAD_BUTTON_SOUTH, true);
    assert_eq!(next(&mut gilrs).event, EventType::ButtonPressed(nec::BTN_SOUTH));
    pad.button(SDL_GAMEPAD_BUTTON_SOUTH, false);
    assert_eq!(next(&mut gilrs).event, EventType::ButtonReleased(nec::BTN_SOUTH));
    pad.button(SDL_GAMEPAD_BUTTON_GUIDE, true);
    assert_eq!(next(&mut gilrs).event, EventType::ButtonPressed(nec::BTN_MODE));
    // The touchpad's button has no name in gilrs.
    pad.button(SDL_GAMEPAD_BUTTON_TOUCHPAD, true);
    quiet(&mut gilrs);

    // The stick's Y points down, a trigger starts at 0. With the first axis SDL reports every axis' value once.
    let mut values = std::collections::BTreeMap::from([(nec::AXIS_LSTICKX, 0)]);
    for (axis, value, code) in [
        (SDL_GAMEPAD_AXIS_LEFTY, -16384, nec::AXIS_LSTICKY),
        (SDL_GAMEPAD_AXIS_RIGHTX, i16::MIN, nec::AXIS_RSTICKX),
        (SDL_GAMEPAD_AXIS_LEFT_TRIGGER, i16::MAX, nec::AXIS_LT2),
    ] {
        pad.axis(axis, value);
        let mut events = vec![next(&mut gilrs)];
        while let Some(event) = gilrs.next_event_blocking(Some(QUIET)) {
            events.push(event);
        }
        for event in events {
            match event.event {
                EventType::AxisValueChanged(value, code) if event.id == id => values.insert(code, value),
                other => panic!("{other:?}"),
            };
        }
        assert_eq!(values.get(&code), Some(&i32::from(value)), "{values:?}");
    }
    values.retain(|_, value| *value != 0);
    let moved = [(nec::AXIS_LSTICKY, -16384), (nec::AXIS_RSTICKX, i32::from(i16::MIN)), (nec::AXIS_LT2, 32767)];
    assert_eq!(values, moved.into());

    // The words of the game's rumble, and their end when no request follows.
    let mut motors = gilrs.gamepad(id).and_then(|g| g.ff_device()).expect("its motors");
    motors.set_ff_state(19_625, 12_233, Duration::from_millis(100));
    let words = 19_625 << 16 | 12_233;
    wait("the rumble", || MOTORS.load(Ordering::SeqCst) == words);
    wait("the rumble's end", || MOTORS.load(Ordering::SeqCst) == 0);
    motors.set_ff_state(u16::MAX, 0, Duration::from_millis(100));
    wait("the strong motor alone", || MOTORS.load(Ordering::SeqCst) == 0xffff_0000);

    // What is held goes to rest before the gamepad is gone.
    pad.detach();
    let mut rest = Vec::new();
    loop {
        match next(&mut gilrs) {
            Event { event: EventType::Disconnected, id: gone, .. } => break assert_eq!(gone, id),
            event => rest.push(event.event),
        }
    }
    let axes = moved.map(|(code, _)| EventType::AxisValueChanged(0, code));
    for event in axes.into_iter().chain([EventType::ButtonReleased(nec::BTN_MODE)]) {
        assert!(rest.contains(&event), "{event:?} is not in {rest:?}");
    }
    assert!(!gilrs.gamepad(id).expect("its entry stays").is_connected());
    // Without the gamepad a request goes nowhere.
    motors.set_ff_state(1, 1, Duration::from_millis(100));
    quiet(&mut gilrs);
}

#[test]
fn a_switch_pro_is_read_and_rumbles_through_sdl() {
    let _alone = alone();
    let mut gilrs = Gilrs::new().expect("the backend");
    let pad = Virtual::attach(c"Test Pro Controller", 0x057e, 0x2009);
    let connected = next(&mut gilrs);
    assert_eq!(connected.event, EventType::Connected);
    let gamepad = gilrs.gamepad(connected.id).expect("its entry");
    assert_eq!((gamepad.vendor_id(), gamepad.product_id()), (Some(0x057e), Some(0x2009)));
    let line = "Test Pro Controller (057e:2009): read with SDL 3.4.20 (HIDAPI, type switchpro";
    assert_eq!(logged(line), 1, "{LINES:#?}");
    // SDL names a button by its place: the lower one, Nintendo's B, is the south one as on every gamepad.
    pad.button(SDL_GAMEPAD_BUTTON_SOUTH, true);
    assert_eq!(next(&mut gilrs).event, EventType::ButtonPressed(nec::BTN_SOUTH));
    let mut motors = gilrs.gamepad(connected.id).and_then(|g| g.ff_device()).expect("its motors");
    motors.set_ff_state(19_625, 12_233, Duration::from_millis(100));
    wait("the rumble", || MOTORS.load(Ordering::SeqCst) == 19_625 << 16 | 12_233);
    wait("the rumble's end", || MOTORS.load(Ordering::SeqCst) == 0);
}

#[test]
fn sdl_leaves_other_and_excluded_gamepads_alone() {
    let _alone = alone();
    let mut gilrs = Gilrs::excluding(&|vendor, product| (vendor, product) == (SONY, DUALSENSE)).expect("the backend");
    let excluded = Virtual::attach(c"Steam's DualSense", SONY, DUALSENSE);
    let xbox = Virtual::attach(c"Test Xbox pad", 0x045e, 0x028e);
    wait("SDL's look at both", || logged("is left alone") == 2);
    quiet(&mut gilrs);
    assert_eq!(logged("0x054c/0x0ce6"), 0, "{LINES:#?}");
    // Another Sony gamepad is read beside them.
    let edge = Virtual::attach(c"Test Edge", SONY, 0x0df2);
    let connected = next(&mut gilrs);
    assert_eq!(gilrs.gamepad(connected.id).map(|g| g.product_id()), Some(Some(0x0df2)));
    for pad in [excluded, xbox, edge] {
        pad.detach();
    }
    assert_eq!(next(&mut gilrs).event, EventType::Disconnected);
}

#[test]
fn the_motors_stop_with_the_backend_and_sdl_starts_again() {
    let _alone = alone();
    for round in 0..3 {
        let mut gilrs = Gilrs::new().expect("the backend");
        let _pad = Virtual::attach(c"Test DualSense", SONY, DUALSENSE);
        let id = next(&mut gilrs).id;
        let mut motors = gilrs.gamepad(id).and_then(|g| g.ff_device()).expect("its motors");
        motors.set_ff_state(40_000, 40_000, Duration::from_secs(60));
        wait("the rumble", || MOTORS.load(Ordering::SeqCst) != 0);
        drop(gilrs);
        assert_eq!(MOTORS.load(Ordering::SeqCst), 0, "round {round}");
        assert_eq!(unsafe { SDL_WasInit(SDL_INIT_GAMEPAD).0 }, 0, "round {round}");
        LINES.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

#[test]
fn a_second_backend_leaves_sdl_to_the_first() {
    let _alone = alone();
    let mut first = Gilrs::new().expect("the backend");
    let mut second = Gilrs::new().expect("another one");
    assert_eq!(logged("SDL already reads the gamepads"), 1, "{LINES:#?}");
    let pad = Virtual::attach(c"Test DualSense", SONY, DUALSENSE);
    assert_eq!(next(&mut first).event, EventType::Connected);
    quiet(&mut second);
    drop(second);
    pad.button(SDL_GAMEPAD_BUTTON_EAST, true);
    assert_eq!(next(&mut first).event, EventType::ButtonPressed(nec::BTN_EAST));
}
