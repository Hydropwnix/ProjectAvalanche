// Project Avalanche patch T31 (Engine/vendor/PATCHES.md): the Windows backend's second source. SDL 3's HIDAPI drivers
// read the gamepads of `crate::sdl_pads` on a thread of their own, which makes every SDL call, and report them through
// the backend's event queue; `crate::sdl_arbiter` keeps Windows.Gaming.Input (WGI) from reading them too.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gilrs_core_sdl::sys::*;

use super::gamepad::{Arbiter, WgiEvent, EVENT_THREAD_SLEEP_TIME};
use crate::sdl_pads::{self, Id, Pad};
use crate::EventType;

/// SDL keeps its state in the process: one [`SdlSource`] at a time.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Events taken out of SDL's queue at a time.
const EVENTS: usize = 64;

// `sdl_pads` has SDL's numbers without SDL, for its tests on other systems: they are the library's.
const _: () = {
    let buttons = [
        SDL_GAMEPAD_BUTTON_SOUTH,
        SDL_GAMEPAD_BUTTON_EAST,
        SDL_GAMEPAD_BUTTON_WEST,
        SDL_GAMEPAD_BUTTON_NORTH,
        SDL_GAMEPAD_BUTTON_BACK,
        SDL_GAMEPAD_BUTTON_GUIDE,
        SDL_GAMEPAD_BUTTON_START,
        SDL_GAMEPAD_BUTTON_LEFT_STICK,
        SDL_GAMEPAD_BUTTON_RIGHT_STICK,
        SDL_GAMEPAD_BUTTON_LEFT_SHOULDER,
        SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER,
        SDL_GAMEPAD_BUTTON_DPAD_UP,
        SDL_GAMEPAD_BUTTON_DPAD_DOWN,
        SDL_GAMEPAD_BUTTON_DPAD_LEFT,
        SDL_GAMEPAD_BUTTON_DPAD_RIGHT,
    ];
    let axes = [
        SDL_GAMEPAD_AXIS_LEFTX,
        SDL_GAMEPAD_AXIS_LEFTY,
        SDL_GAMEPAD_AXIS_RIGHTX,
        SDL_GAMEPAD_AXIS_RIGHTY,
        SDL_GAMEPAD_AXIS_LEFT_TRIGGER,
        SDL_GAMEPAD_AXIS_RIGHT_TRIGGER,
    ];
    let mut i = 0;
    while i < sdl_pads::BUTTONS.len() {
        assert!(buttons[i].0 == sdl_pads::BUTTONS[i].0 as c_int);
        i += 1;
    }
    i = 0;
    while i < sdl_pads::AXES.len() {
        assert!(axes[i].0 == sdl_pads::AXES[i].0 as c_int);
        i += 1;
    }
    assert!(SDL_POWERSTATE_ON_BATTERY.0 == 1 && SDL_POWERSTATE_NO_BATTERY.0 == 2);
    assert!(SDL_POWERSTATE_CHARGING.0 == 3 && SDL_POWERSTATE_CHARGED.0 == 4);
};

pub(super) fn lock(arbiter: &Mutex<Arbiter>) -> MutexGuard<'_, Arbiter> {
    arbiter.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread that reads SDL's gamepads. Dropping it stops the motors, closes the gamepads and SDL, and waits for it.
#[derive(Debug)]
pub(super) struct SdlSource {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SdlSource {
    /// Starts reading the gamepads `listed`. Without SDL (none listed, no thread, SDL does not start) every controller
    /// is WGI's, and the arbiter knows.
    pub(super) fn start(listed: Vec<Id>, arbiter: &Arc<Mutex<Arbiter>>, tx: Sender<WgiEvent>) -> Option<Self> {
        if listed.is_empty() {
            info!("SDL reads no gamepad: every one it would read is excluded");
            lock(arbiter).sdl_ended();
            return None;
        }
        if RUNNING.swap(true, Ordering::AcqRel) {
            warn!("SDL already reads the gamepads for another Gilrs of this process: this one has them from Windows");
            lock(arbiter).sdl_ended();
            return None;
        }
        let ended = Ended(arbiter.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let (arbiter, stopped) = (arbiter.clone(), stop.clone());
        // (without a thread the closure is dropped, and `ended` with it)
        let spawned = thread::Builder::new().name("gilrs-sdl".to_owned()).spawn(move || {
            let _ended = ended;
            match Sdl::start(listed) {
                Ok(mut sdl) => {
                    while !stopped.load(Ordering::Acquire) {
                        let began = Instant::now();
                        sdl.poll(&arbiter, &tx);
                        lock(&arbiter).sdl_looked(began);
                        thread::sleep(Duration::from_millis(EVENT_THREAD_SLEEP_TIME));
                    }
                }
                Err(e) => error!("SDL does not read the gamepads ({e}): Windows.Gaming.Input reads them all"),
            }
        });
        match spawned {
            Ok(thread) => Some(SdlSource { stop, thread: Some(thread) }),
            Err(e) => {
                error!("no thread for SDL's gamepads ({e}): Windows.Gaming.Input reads them all");
                None
            }
        }
    }
}

impl Drop for SdlSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.thread.take().is_some_and(|thread| thread.join().is_err()) {
            error!("the thread of SDL's gamepads had panicked");
        }
    }
}

/// However the thread ends, WGI gets the gamepads, and another `Gilrs` may start SDL again.
struct Ended(Arc<Mutex<Arbiter>>);

impl Drop for Ended {
    fn drop(&mut self) {
        lock(&self.0).sdl_ended();
        RUNNING.store(false, Ordering::Release);
    }
}

/// A gamepad SDL has open.
struct Open {
    gamepad: *mut SDL_Gamepad,
    pad: Arc<Pad>,
    /// A refused rumble was logged.
    refused: bool,
}

/// SDL's gamepad subsystem, on the thread that started it.
struct Sdl {
    listed: Vec<Id>,
    open: Vec<Open>,
    events: Vec<SDL_Event>,
}

impl Sdl {
    fn start(listed: Vec<Id>) -> Result<Self, String> {
        let list = CString::new(sdl_pads::device_list(&listed)).map_err(|e| e.to_string())?;
        // SAFETY: SDL starts here, once in this process at a time (`RUNNING`), and this thread makes all of its calls.
        // The names and values are NUL-terminated and SDL copies them; `log_line` is a function for the whole run.
        unsafe {
            SDL_SetMainReady();
            SDL_SetLogOutputFunction(Some(log_line), std::ptr::null_mut());
            // SDL opens the listed gamepads and no other device (`SDL_ShouldIgnoreGamepad` asks this list before a
            // device is opened). The list is gilrs' word on SDL's own variables too (patch T26), so it goes before them.
            if !SDL_SetHintWithPriority(SDL_HINT_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT, list.as_ptr(), SDL_HINT_OVERRIDE)
            {
                return Err(format!("its list of gamepads was refused: {}", error()));
            }
            // Its other two drivers that are built: XInput pads are WGI's, and Raw Input could take a listed gamepad
            // from the HIDAPI driver.
            for driver in [SDL_HINT_XINPUT_ENABLED, SDL_HINT_JOYSTICK_RAWINPUT] {
                if !SDL_SetHintWithPriority(driver, c"0".as_ptr(), SDL_HINT_OVERRIDE) {
                    let driver = text(driver).unwrap_or_default();
                    return Err(format!("{driver} could not be switched off: {}", error()));
                }
            }
            for (name, value) in [
                // PORT(choice): SDL's enhanced reports are on ("1", SDL 3.4.20's default, said here so that no later
                // SDL decides otherwise). A PlayStation pad has rumble over Bluetooth only in them (`SDL_hints.h`,
                // SDL_HINT_JOYSTICK_ENHANCED_REPORTS; `SDL_hidapi_ps5.c`, `SDL_hidapi_ps4.c`), and a pad Steam or
                // another game has switched is in them anyway. The price: a PlayStation pad on Bluetooth stays in
                // them until it is switched off and on, so a program that reads it by its report descriptor
                // (DirectInput, Windows.Gaming.Input) and not through SDL gets no input from it until then, as after
                // Steam. By USB nothing changes, and a Switch pad gets its simple report back when SDL closes it. The
                // environment's SDL_JOYSTICK_ENHANCED_REPORTS goes before this ("auto": from the first rumble on;
                // "0": never, without rumble). The console's pads had one report.
                (SDL_HINT_JOYSTICK_ENHANCED_REPORTS, c"1"),
                // The game and the launcher decide what a pad does without the window's focus; SDL sees no window.
                (SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, c"1"),
                // The process' signals and Windows' timer resolution stay as the program has them.
                (SDL_HINT_NO_SIGNAL_HANDLERS, c"1"),
                (SDL_HINT_TIMER_RESOLUTION, c"0"),
            ] {
                if !SDL_SetHintWithPriority(name, value.as_ptr(), SDL_HINT_NORMAL) {
                    let name = text(name).unwrap_or_default();
                    info!("SDL keeps the environment's {name} (not {}): {}", value.to_string_lossy(), error());
                }
            }
            if !SDL_Init(SDL_INIT_GAMEPAD) {
                let e = error();
                SDL_Quit();
                return Err(e);
            }
            info!("SDL {} reads these gamepads when they connect: {}", version(), list.to_string_lossy());
        }
        Ok(Sdl { listed, open: Vec::new(), events: vec![SDL_Event::default(); EVENTS] })
    }

    /// One look: SDL finds and loses devices and reads the open ones, its events go on, the motors get their requests.
    fn poll(&mut self, arbiter: &Mutex<Arbiter>, tx: &Sender<WgiEvent>) {
        // SAFETY: SDL runs, on this thread. `events` holds `EVENTS` events for SDL to write.
        unsafe { SDL_UpdateGamepads() };
        loop {
            let taken = unsafe {
                SDL_PeepEvents(
                    self.events.as_mut_ptr(),
                    EVENTS as c_int,
                    SDL_GETEVENT,
                    SDL_EVENT_FIRST.0,
                    SDL_EVENT_LAST.0,
                )
            };
            let taken = usize::try_from(taken).unwrap_or(0).min(EVENTS);
            for i in 0..taken {
                let event = self.events[i];
                self.event(&event, arbiter, tx);
            }
            if taken < EVENTS {
                break;
            }
        }
        for open in &mut self.open {
            let Some(rumble) = open.pad.take_rumble() else { continue };
            // SAFETY: the gamepad is open. Equal requests only move SDL's end of the rumble, without a report.
            let done = unsafe { SDL_RumbleGamepad(open.gamepad, rumble.strong, rumble.weak, rumble.milliseconds) };
            if !done && !open.refused {
                open.refused = true;
                warn!("SDL: {} does not rumble: {}", open.pad.name, error());
            }
        }
    }

    fn event(&mut self, event: &SDL_Event, arbiter: &Mutex<Arbiter>, tx: &Sender<WgiEvent>) {
        // SAFETY: SDL wrote the event, and its type says which of the union's structs it is; all are plain numbers.
        unsafe {
            match SDL_EventType(event.r#type) {
                SDL_EVENT_GAMEPAD_ADDED => self.added(event.gdevice.which, arbiter, tx),
                SDL_EVENT_GAMEPAD_REMOVED => self.removed(event.gdevice.which, arbiter, tx),
                SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => {
                    let button = event.gbutton;
                    if let Some(code) = sdl_pads::button(button.button) {
                        let event =
                            if button.down { EventType::ButtonPressed(code) } else { EventType::ButtonReleased(code) };
                        self.send(button.which, event, tx);
                    }
                }
                SDL_EVENT_GAMEPAD_AXIS_MOTION => {
                    if let Some(code) = sdl_pads::axis(event.gaxis.axis) {
                        let event_type = EventType::AxisValueChanged(event.gaxis.value.into(), code);
                        self.send(event.gaxis.which, event_type, tx);
                    }
                }
                SDL_EVENT_JOYSTICK_BATTERY_UPDATED => {
                    let battery = event.jbattery;
                    if let Some(open) = self.open.iter().find(|o| o.pad.instance == battery.which.0) {
                        open.pad.set_power(sdl_pads::power(battery.state.0, battery.percent));
                    }
                }
                _ => {}
            }
        }
    }

    /// An open gamepad's event (the backend's end of the queue is there as long as this thread).
    fn send(&self, which: SDL_JoystickID, event: EventType, tx: &Sender<WgiEvent>) {
        if let Some(open) = self.open.iter().find(|o| o.pad.instance == which.0) {
            let _ = tx.send(WgiEvent::of_sdl(open.pad.clone(), event));
        }
    }

    fn added(&mut self, which: SDL_JoystickID, arbiter: &Mutex<Arbiter>, tx: &Sender<WgiEvent>) {
        // SAFETY: SDL runs, on this thread; `gamepad` is checked for null and open from here on, and its strings are
        // copied before another call.
        unsafe {
            let id = Id { vendor: SDL_GetGamepadVendorForID(which), product: SDL_GetGamepadProductForID(which) };
            if !self.listed.contains(&id) || self.open.iter().any(|o| o.pad.instance == which.0) {
                debug!("SDL's gamepad {} ({:04x}:{:04x}) is left alone", which.0, id.vendor, id.product);
                return;
            }
            let gamepad = SDL_OpenGamepad(which);
            if gamepad.is_null() {
                warn!("SDL cannot open {:04x}:{:04x}: {}", id.vendor, id.product, error());
                return;
            }
            let path = text(SDL_GetGamepadPath(gamepad));
            let key = text(SDL_GetGamepadSerial(gamepad))
                .or_else(|| path.clone())
                .unwrap_or_else(|| format!("connection {}", which.0));
            let name = text(SDL_GetGamepadName(gamepad)).unwrap_or_else(|| "unknown".to_owned());
            let capabilities = SDL_GetGamepadProperties(gamepad);
            let rumbles = SDL_GetBooleanProperty(capabilities, SDL_PROP_GAMEPAD_CAP_RUMBLE_BOOLEAN, false);
            let pad = Arc::new(Pad::new(which.0, key, name, id, rumbles));
            let mut percent = -1;
            let state = SDL_GetGamepadPowerInfo(gamepad, &mut percent);
            pad.set_power(sdl_pads::power(state.0, percent));
            info!(
                "{} ({:04x}:{:04x}): read with SDL {} (HIDAPI, type {}, {}, {})",
                pad.name,
                id.vendor,
                id.product,
                version(),
                text(SDL_GetGamepadStringForType(SDL_GetRealGamepadType(gamepad))).unwrap_or_default(),
                match SDL_GetGamepadConnectionState(gamepad) {
                    SDL_JOYSTICK_CONNECTION_WIRED => "by cable",
                    SDL_JOYSTICK_CONNECTION_WIRELESS => "wireless",
                    _ => "connection not known",
                },
                if rumbles { "rumble" } else { "no rumble" },
            );
            // One step for WGI's thread: its copy of the gamepad goes before this one comes.
            let mut arbiter = lock(arbiter);
            for controller in arbiter.sdl_opened(which.0, sdl_pads::ids_of(id.vendor, id.product, path.as_deref())) {
                let _ = tx.send(WgiEvent::new(controller, EventType::Disconnected));
            }
            let _ = tx.send(WgiEvent::of_sdl(pad.clone(), EventType::Connected));
            self.open.push(Open { gamepad, pad, refused: false });
        }
    }

    fn removed(&mut self, which: SDL_JoystickID, arbiter: &Mutex<Arbiter>, tx: &Sender<WgiEvent>) {
        let Some(i) = self.open.iter().position(|o| o.pad.instance == which.0) else { return };
        let Open { gamepad, pad, .. } = self.open.swap_remove(i);
        // SAFETY: opened in `added`, closed once: it is no longer in `open`.
        unsafe { SDL_CloseGamepad(gamepad) };
        let mut arbiter = lock(arbiter);
        let _ = tx.send(WgiEvent::of_sdl(pad, EventType::Disconnected));
        arbiter.sdl_closed(Instant::now(), which.0);
    }
}

impl Drop for Sdl {
    fn drop(&mut self) {
        // SAFETY: each gamepad is open and closed once (SDL stops its motors and gives a Switch pad its simple report
        // back); after `SDL_Quit` this thread makes no SDL call.
        unsafe {
            for open in self.open.drain(..) {
                SDL_CloseGamepad(open.gamepad);
            }
            SDL_Quit();
        }
    }
}

/// A C string of SDL's, copied; `None` for a null pointer or an empty text.
///
/// # Safety
/// `text` is null or points to a NUL-terminated string that stays while this runs.
unsafe fn text(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let text = CStr::from_ptr(text).to_string_lossy();
    (!text.is_empty()).then(|| text.into_owned())
}

/// What SDL says of its last failed call on this thread.
fn error() -> String {
    // SAFETY: SDL returns this thread's own message, never null.
    unsafe { text(SDL_GetError()) }.unwrap_or_else(|| "no reason given".to_owned())
}

/// The linked library's version (the crate's bindings are made for the same: `sdl/Cargo.toml`).
fn version() -> String {
    let v = SDL_GetVersion();
    format!("{}.{}.{}", v / 1_000_000, v / 1000 % 1000, v % 1000)
}

/// SDL's own messages, in the program's log in place of the debugger's window or the console of its parent.
unsafe extern "C" fn log_line(_: *mut c_void, _: c_int, priority: SDL_LogPriority, message: *const c_char) {
    let message = text(message).unwrap_or_default();
    if priority.0 >= SDL_LOG_PRIORITY_WARN.0 {
        warn!("SDL: {message}");
    } else {
        debug!("SDL: {message}");
    }
}
