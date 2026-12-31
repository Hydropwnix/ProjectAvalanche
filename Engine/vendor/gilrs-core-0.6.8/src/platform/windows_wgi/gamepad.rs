// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

use super::sdl::{lock, SdlSource};
use super::FfDevice;
use crate::native_ev_codes as nec;
use crate::sdl_arbiter::{self, Change, Controller};
use crate::sdl_pads::{self, Pad};
use crate::wgi_reading::{raw_axis_value, raw_controller_guid, Readings, Timestamped};
use crate::{utils, AxisInfo, Event, EventType, PlatformError, PowerInfo};

#[cfg(feature = "serde-serialize")]
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;
use windows::core::HSTRING;
use windows::Devices::Power::BatteryReport;
use windows::Foundation::EventHandler;
use windows::Gaming::Input::{
    GameControllerSwitchPosition, Gamepad as WgiGamepad, GamepadButtons, GamepadReading,
    RawGameController,
};
use windows::System::Power::BatteryStatus;

// Project Avalanche patch T25: SDL_HARDWARE_BUS_USB (0x03) moved to `crate::wgi_reading` with the GUID.
// const SDL_HARDWARE_BUS_BLUETOOTH: u32 = 0x05;

// The general consensus is that standard xbox controllers poll at ~125 hz which
// means 8 ms between updates.
// Seems like a good target for how often we update the background thread.
// Project Avalanche patch T31: the SDL thread sleeps as long.
pub(super) const EVENT_THREAD_SLEEP_TIME: u64 = 8;

/// Project Avalanche patch T31: which of the backend's two sources offers a gamepad both can see, by
/// `NonRoamableId`.
pub(super) type Arbiter = sdl_arbiter::Arbiter<HSTRING, RawGameController>;

const WGI_TO_GILRS_BUTTON_MAP: [(GamepadButtons, crate::EvCode); 14] = [
    (GamepadButtons::DPadUp, nec::BTN_DPAD_UP),
    (GamepadButtons::DPadDown, nec::BTN_DPAD_DOWN),
    (GamepadButtons::DPadLeft, nec::BTN_DPAD_LEFT),
    (GamepadButtons::DPadRight, nec::BTN_DPAD_RIGHT),
    (GamepadButtons::Menu, nec::BTN_START),
    (GamepadButtons::View, nec::BTN_SELECT),
    (GamepadButtons::LeftThumbstick, nec::BTN_LTHUMB),
    (GamepadButtons::RightThumbstick, nec::BTN_RTHUMB),
    (GamepadButtons::LeftShoulder, nec::BTN_LT),
    (GamepadButtons::RightShoulder, nec::BTN_RT),
    (GamepadButtons::A, nec::BTN_SOUTH),
    (GamepadButtons::B, nec::BTN_EAST),
    (GamepadButtons::X, nec::BTN_WEST),
    (GamepadButtons::Y, nec::BTN_NORTH),
];

/// Project Avalanche patch T31: whose event it is: a controller of Windows.Gaming.Input or a gamepad SDL has open.
#[derive(Debug)]
enum Source {
    Wgi(RawGameController),
    Sdl(Arc<Pad>),
}

/// This is similar to `gilrs_core::Event` but has a raw_game_controller that still needs to be
/// converted to a gilrs gamepad id.
#[derive(Debug)]
pub(super) struct WgiEvent {
    source: Source,
    event: EventType,
    pub time: SystemTime,
}

impl WgiEvent {
    pub(super) fn new(raw_game_controller: RawGameController, event: EventType) -> Self {
        let time = utils::time_now();
        WgiEvent {
            source: Source::Wgi(raw_game_controller),
            event,
            time,
        }
    }

    /// Project Avalanche patch T31: an event of a gamepad SDL has open.
    pub(super) fn of_sdl(pad: Arc<Pad>, event: EventType) -> Self {
        WgiEvent {
            source: Source::Sdl(pad),
            event,
            time: utils::time_now(),
        }
    }
}

/// Project Avalanche patch T31: a controller's vendor and product, 0 for what it does not say.
fn controller_id(controller: &RawGameController) -> sdl_pads::Id {
    sdl_pads::Id {
        vendor: controller.HardwareVendorId().unwrap_or(0),
        product: controller.HardwareProductId().unwrap_or(0),
    }
}

#[derive(Debug)]
pub struct Gilrs {
    gamepads: Vec<Gamepad>,
    rx: Receiver<WgiEvent>,
    join_handle: Option<JoinHandle<()>>,
    stop_tx: Sender<()>,
    /// Project Avalanche patch T31: the gamepads read through SDL.
    sdl: Option<SdlSource>,
}

impl Gilrs {
    pub(crate) fn new() -> Result<Self, PlatformError> {
        Self::excluding(&|_, _| false)
    }

    /// Project Avalanche patch T31: as `new`; SDL does not open the gamepads `excluded` names by vendor and product.
    pub(crate) fn excluding(excluded: &dyn Fn(u16, u16) -> bool) -> Result<Self, PlatformError> {
        let listed = sdl_pads::listed(excluded);
        let arbiter = Arbiter::new(listed.clone());
        let raw_game_controllers = RawGameController::RawGameControllers()
            .map_err(|e| PlatformError::Other(Box::new(e)))?;
        let count = raw_game_controllers
            .Size()
            .map_err(|e| PlatformError::Other(Box::new(e)))?;
        // Intentionally avoiding using RawGameControllers.into_iter() as it triggers a crash when
        // the app is run through steam.
        // https://gitlab.com/gilrs-project/gilrs/-/issues/132
        // Project Avalanche patch T31: a controller SDL may read is not in this first list. SDL reports it, or the
        // thread below when the arbiter gives it to WGI.
        let mut gamepads = Vec::new();
        for i in 0..count {
            let controller = raw_game_controllers
                .GetAt(i)
                .map_err(|e| PlatformError::Other(Box::new(e)))?;
            if !arbiter.is_listed(controller_id(&controller)) {
                gamepads.push(Gamepad::new(gamepads.len() as u32, controller)?);
            }
        }

        let (tx, rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel();
        let arbiter = Arc::new(Mutex::new(arbiter));
        let join_handle = Some(Self::spawn_thread(
            tx.clone(),
            stop_rx,
            listed.clone(),
            arbiter.clone(),
        ));
        let sdl = SdlSource::start(listed, &arbiter, tx);
        Ok(Gilrs {
            gamepads,
            rx,
            join_handle,
            stop_tx,
            sdl,
        })
    }

    fn spawn_thread(
        tx: Sender<WgiEvent>,
        stop_rx: Receiver<()>,
        listed: Vec<sdl_pads::Id>,
        arbiter: Arc<Mutex<Arbiter>>,
    ) -> JoinHandle<()> {
        let added_tx = tx.clone();
        // Project Avalanche patch T31: a controller SDL may read is reported by the thread below, as the arbiter
        // decides, not by these two handlers. They do not wait for the arbiter: the thread calls WGI while it holds
        // it, and WGI calls the handlers.
        let sdl_may_read = listed.clone();
        let added_handler = EventHandler::<RawGameController>::new(move |_, g| {
            if let Some(g) = g.as_ref() {
                if sdl_may_read.contains(&controller_id(g)) {
                    return Ok(());
                }
                added_tx
                    .send(WgiEvent::new(g.clone(), EventType::Connected))
                    .expect("should be able to send to main thread");
            }
            Ok(())
        });
        let controller_added_token =
            RawGameController::RawGameControllerAdded(&added_handler).unwrap();

        let removed_tx = tx.clone();
        let removed_handler = EventHandler::<RawGameController>::new(move |_, g| {
            if let Some(g) = g.as_ref() {
                if listed.contains(&controller_id(g)) {
                    return Ok(());
                }
                removed_tx
                    .send(WgiEvent::new(g.clone(), EventType::Disconnected))
                    .expect("should be able to send to main thread");
            }
            Ok(())
        });
        let controller_removed_token =
            RawGameController::RawGameControllerRemoved(&removed_handler).unwrap();

        std::thread::Builder::new()
            .name("gilrs".to_owned())
            .spawn(move || {
                let mut controllers: Vec<RawGameController> = Vec::new();
                // To avoid allocating every update, store old and new readings for every controller
                // and swap their memory
                // Project Avalanche patch T25: the last taken reading and the poll's buffer, taken as SDL takes a
                // reading (`crate::wgi_reading`).
                let mut readings: Vec<(HSTRING, Readings<Reading>)> = Vec::new();
                let mut last_failed_get_id: Option<Instant> = None;
                let mut last_failed_reading: Option<Instant> = None;
                // Project Avalanche patch T31: the listed controllers of this look, for the arbiter.
                let mut listed: Vec<Controller<HSTRING, RawGameController>> = Vec::new();
                loop {
                    match stop_rx.try_recv() {
                        Ok(_) => break,
                        Err(TryRecvError::Disconnected) => {
                            warn!("stop_rx channel disconnected prematurely");
                            break;
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                    controllers.clear();
                    listed.clear();
                    // Project Avalanche patch T31: whether WGI listed its controllers at all.
                    let mut complete = false;
                    // Avoiding using RawGameControllers().into_iter() here due to it causing an
                    // unhandled exception when the app is running through steam.
                    // https://gitlab.com/gilrs-project/gilrs/-/issues/132
                    if let Ok(raw_game_controllers) = RawGameController::RawGameControllers() {
                        let count = raw_game_controllers.Size().unwrap_or_default();
                        for index in 0..count {
                            if let Ok(controller) = raw_game_controllers.GetAt(index) {
                                controllers.push(controller);
                            }
                        }
                        complete = true;
                    }

                    // Project Avalanche patch T31: a controller SDL may read is WGI's only while the arbiter says so.
                    // The arbiter is held until this look's events are sent, so that none of them follows the
                    // Disconnected SDL's thread sends for a controller it takes over.
                    let mut arbiter = lock(&arbiter);
                    if complete {
                        for controller in controllers.iter() {
                            let id = controller_id(controller);
                            if arbiter.is_listed(id) {
                                if let Ok(key) = controller.NonRoamableId() {
                                    let controller = controller.clone();
                                    listed.push(Controller { key, id, controller });
                                }
                            }
                        }
                        for change in arbiter.wgi_lists(Instant::now(), &listed) {
                            let event = match change {
                                Change::Connected(controller) => {
                                    let id = controller_id(&controller);
                                    info!(
                                        "SDL has not taken {:04x}:{:04x}: Windows.Gaming.Input \
                                         reads it",
                                        id.vendor, id.product
                                    );
                                    WgiEvent::new(controller, EventType::Connected)
                                }
                                Change::Disconnected(controller) => {
                                    WgiEvent::new(controller, EventType::Disconnected)
                                }
                            };
                            let _ = tx.send(event);
                        }
                    }

                    for controller in controllers.iter() {
                        let id: HSTRING = match controller.NonRoamableId() {
                            Ok(id) => id,
                            Err(e) => {
                                if last_failed_get_id.map_or(true, |x| x.elapsed().as_secs() > 59) {
                                    error!(
                                        "Failed to get gamepad id: {e}! Skipping reading events \
                                         for this gamepad."
                                    );
                                    last_failed_get_id = Some(Instant::now());
                                }

                                continue;
                            }
                        };
                        // Project Avalanche patch T31: a controller held back is not read; when it is offered, its
                        // first reading then is the base of the comparisons.
                        if arbiter.is_listed(controller_id(controller)) && !arbiter.offers(&id) {
                            readings.retain(|(other_id, ..)| id != *other_id);
                            continue;
                        }
                        // Find readings for this controller or insert new ones.
                        let index = match readings.iter().position(|(other_id, ..)| id == *other_id)
                        {
                            None => {
                                // Project Avalanche patch T25: a first reading that fails is tried again at the
                                // next poll (gilrs-core 0.6.8 unwrapped it, which ended this thread and with it every
                                // controller's input).
                                let first = match WgiGamepad::FromGameController(controller) {
                                    Ok(wgi_gamepad) => {
                                        wgi_gamepad.GetCurrentReading().map(Reading::Gamepad)
                                    }
                                    _ => RawGamepadReading::new(controller).map(Reading::Raw),
                                };
                                match first {
                                    Ok(reading) => {
                                        readings.push((id, Readings::new(reading)));
                                        readings.len() - 1
                                    }
                                    Err(e) => {
                                        if last_failed_reading
                                            .map_or(true, |x| x.elapsed().as_secs() > 59)
                                        {
                                            error!("The first reading of a gamepad failed: {e}");
                                            last_failed_reading = Some(Instant::now());
                                        }
                                        continue;
                                    }
                                }
                            }
                            Some(i) => i,
                        };

                        // Project Avalanche patch T25: the reading is taken as SDL takes one and compared with the
                        // last taken reading; a skipped reading or a failed read leaves that base as it is
                        // (`crate::wgi_reading`). gilrs-core 0.6.8 swapped first and skipped after, and logged a
                        // failing read at every poll.
                        let (_, controller_readings) = &mut readings[index];
                        if let Err(e) = controller_readings.poll(
                            |reading| reading.update(controller),
                            |old, new| Reading::send_events_for_differences(old, new, controller, &tx),
                        ) {
                            if e.code().is_err()
                                && last_failed_reading.map_or(true, |x| x.elapsed().as_secs() > 59)
                            {
                                error!("Reading::update() function failed with {e}");
                                last_failed_reading = Some(Instant::now());
                            }
                        }
                    }
                    drop(arbiter);
                    thread::sleep(Duration::from_millis(EVENT_THREAD_SLEEP_TIME));
                }

                if let Err(e) =
                    RawGameController::RemoveRawGameControllerAdded(controller_added_token)
                {
                    error!("Failed to remove RawGameControllerAdded event handler: {e}");
                }

                if let Err(e) =
                    RawGameController::RemoveRawGameControllerRemoved(controller_removed_token)
                {
                    error!("Failed to remove RawGameControllerRemoved event handler: {e}");
                }
            })
            .expect("failed to spawn thread")
    }

    pub(crate) fn next_event(&mut self) -> Option<Event> {
        self.rx
            .try_recv()
            .ok()
            .and_then(|wgi_event: WgiEvent| self.handle_event(wgi_event))
    }

    pub(crate) fn next_event_blocking(&mut self, timeout: Option<Duration>) -> Option<Event> {
        if let Some(timeout) = timeout {
            self.rx
                .recv_timeout(timeout)
                .ok()
                .and_then(|wgi_event: WgiEvent| self.handle_event(wgi_event))
        } else {
            self.rx
                .recv()
                .ok()
                .and_then(|wgi_event: WgiEvent| self.handle_event(wgi_event))
        }
    }

    fn handle_event(&mut self, wgi_event: WgiEvent) -> Option<Event> {
        // Find the index of the gamepad in our vec or insert it
        // Project Avalanche patch T31: of the event's source; a gamepad of SDL's that comes back has a new connection.
        let id = match wgi_event.source {
            Source::Wgi(raw_game_controller) => {
                match self.gamepads.iter().position(|gamepad| {
                    match (&gamepad.device, raw_game_controller.NonRoamableId()) {
                        (Device::Wgi(device), Ok(id)) => id == device.non_roamable_id,
                        _ => false,
                    }
                }) {
                    Some(id) => id,
                    None => match Gamepad::new(self.gamepads.len() as u32, raw_game_controller) {
                        Ok(gamepad) => {
                            self.gamepads.push(gamepad);
                            self.gamepads.len() - 1
                        }
                        Err(_) => {
                            return None;
                        }
                    },
                }
            }
            Source::Sdl(pad) => {
                let known = self.gamepads.iter().map(|gamepad| match &gamepad.device {
                    Device::Sdl(known) => Some((&**known, gamepad.is_connected)),
                    Device::Wgi(_) => None,
                });
                let id = sdl_pads::position(known, &pad).unwrap_or(self.gamepads.len());
                if id == self.gamepads.len() {
                    self.gamepads.push(Gamepad::of_sdl(id as u32, pad));
                } else if wgi_event.event == EventType::Connected {
                    self.gamepads[id] = Gamepad::of_sdl(id as u32, pad);
                }
                id
            }
        };

        match wgi_event.event {
            EventType::Connected => self.gamepads[id].is_connected = true,
            EventType::Disconnected => self.gamepads[id].is_connected = false,
            _ => (),
        }
        Some(Event {
            id,
            event: wgi_event.event,
            time: wgi_event.time,
        })
    }

    pub fn gamepad(&self, id: usize) -> Option<&Gamepad> {
        self.gamepads.get(id)
    }

    pub fn last_gamepad_hint(&self) -> usize {
        self.gamepads.len()
    }
}

impl Drop for Gilrs {
    fn drop(&mut self) {
        // Project Avalanche patch T31: SDL's thread first, which uses the arbiter and the event queue too.
        drop(self.sdl.take());
        if let Err(e) = self.stop_tx.send(()) {
            warn!("Failed to send stop signal to thread: {e:?}");
        }
        if let Err(e) = self.join_handle.take().unwrap().join() {
            warn!("Failed to join thread: {e:?}");
        }
    }
}

#[derive(Debug, Clone)]
struct RawGamepadReading {
    axes: Vec<f64>,
    buttons: Vec<bool>,
    switches: Vec<GameControllerSwitchPosition>,
    time: u64,
}

impl RawGamepadReading {
    fn new(raw_game_controller: &RawGameController) -> windows::core::Result<Self> {
        let axis_count = raw_game_controller.AxisCount()? as usize;
        let button_count = raw_game_controller.ButtonCount()? as usize;
        let switch_count = raw_game_controller.SwitchCount()? as usize;
        let mut new = Self {
            axes: vec![0.0; axis_count],
            buttons: vec![false; button_count],
            switches: vec![GameControllerSwitchPosition::default(); switch_count],
            time: 0,
        };
        new.time = raw_game_controller.GetCurrentReading(
            &mut new.buttons,
            &mut new.switches,
            &mut new.axes,
        )?;
        Ok(new)
    }

    fn update(&mut self, raw_game_controller: &RawGameController) -> windows::core::Result<()> {
        self.time = raw_game_controller.GetCurrentReading(
            &mut self.buttons,
            &mut self.switches,
            &mut self.axes,
        )?;
        Ok(())
    }
}

/// Treats switches like a two axes similar to a Directional pad.
/// Returns a tuple containing the values of the x and y axis.
/// Value's range is -1 to 1.
fn direction_from_switch(switch: GameControllerSwitchPosition) -> (i32, i32) {
    match switch {
        GameControllerSwitchPosition::Up => (0, 1),
        GameControllerSwitchPosition::Down => (0, -1),
        GameControllerSwitchPosition::Right => (1, 0),
        GameControllerSwitchPosition::Left => (-1, 0),
        GameControllerSwitchPosition::UpLeft => (-1, 1),
        GameControllerSwitchPosition::UpRight => (1, 1),
        GameControllerSwitchPosition::DownLeft => (-1, -1),
        GameControllerSwitchPosition::DownRight => (1, -1),
        _ => (0, 0),
    }
}

#[derive(Clone)]
enum Reading {
    Raw(RawGamepadReading),
    Gamepad(GamepadReading),
}

// Project Avalanche patch T25: the timestamp `crate::wgi_reading` decides by.
impl Timestamped for Reading {
    fn timestamp(&self) -> u64 {
        match self {
            Reading::Raw(r) => r.time,
            Reading::Gamepad(r) => r.Timestamp,
        }
    }
}

impl Reading {
    fn update(&mut self, controller: &RawGameController) -> windows::core::Result<()> {
        match self {
            Reading::Raw(raw_reading) => {
                raw_reading.update(controller)?;
            }
            Reading::Gamepad(gamepad_reading) => {
                let gamepad: WgiGamepad = WgiGamepad::FromGameController(controller)?;
                *gamepad_reading = gamepad.GetCurrentReading()?;
            }
        }
        Ok(())
    }

    fn send_events_for_differences(
        old: &Self,
        new: &Self,
        controller: &RawGameController,
        tx: &Sender<WgiEvent>,
    ) {
        match (old, new) {
            // WGI RawGameController
            (Reading::Raw(old), Reading::Raw(new)) => {
                // Axis changes
                for index in 0..new.axes.len() {
                    if old.axes.get(index) != new.axes.get(index) {
                        // https://github.com/libsdl-org/SDL/blob/6af17369ca773155bd7f39b8801725c4a6d52e4f/src/joystick/windows/SDL_windows_gaming_input.c#L863
                        // Project Avalanche patch T25: the conversion moved to `crate::wgi_reading`, unchanged.
                        let value = raw_axis_value(new.axes[index]);
                        let event_type = EventType::AxisValueChanged(
                            value,
                            crate::EvCode(EvCode {
                                kind: EvCodeKind::Axis,
                                index: index as u32,
                            }),
                        );
                        tx.send(WgiEvent::new(controller.clone(), event_type))
                            .unwrap()
                    }
                }
                for index in 0..new.buttons.len() {
                    if old.buttons.get(index) != new.buttons.get(index) {
                        let event_type = match new.buttons[index] {
                            true => EventType::ButtonPressed(crate::EvCode(EvCode {
                                kind: EvCodeKind::Button,
                                index: index as u32,
                            })),
                            false => EventType::ButtonReleased(crate::EvCode(EvCode {
                                kind: EvCodeKind::Button,
                                index: index as u32,
                            })),
                        };
                        tx.send(WgiEvent::new(controller.clone(), event_type))
                            .unwrap()
                    }
                }

                for index in 0..old.switches.len() {
                    let (old_x, old_y) = direction_from_switch(old.switches[index]);
                    let (new_x, new_y) = direction_from_switch(new.switches[index]);
                    if old_x != new_x {
                        let event_type = EventType::AxisValueChanged(
                            new_x,
                            crate::EvCode(EvCode {
                                kind: EvCodeKind::Switch,
                                index: (index * 2) as u32,
                            }),
                        );
                        tx.send(WgiEvent::new(controller.clone(), event_type))
                            .unwrap()
                    }
                    if old_y != new_y {
                        let event_type = EventType::AxisValueChanged(
                            -new_y,
                            crate::EvCode(EvCode {
                                kind: EvCodeKind::Switch,
                                index: (index * 2) as u32 + 1,
                            }),
                        );
                        tx.send(WgiEvent::new(controller.clone(), event_type))
                            .unwrap()
                    }
                }
            }
            // WGI Gamepad
            (Reading::Gamepad(old), Reading::Gamepad(new)) => {
                #[rustfmt::skip]
                let axes = [
                    (new.LeftTrigger, old.LeftTrigger, nec::AXIS_LT2, 1.0),
                    (new.RightTrigger, old.RightTrigger, nec::AXIS_RT2, 1.0),
                    (new.LeftThumbstickX, old.LeftThumbstickX, nec::AXIS_LSTICKX, 1.0),
                    (new.LeftThumbstickY, old.LeftThumbstickY, nec::AXIS_LSTICKY, -1.0),
                    (new.RightThumbstickX, old.RightThumbstickX, nec::AXIS_RSTICKX, 1.0),
                    (new.RightThumbstickY, old.RightThumbstickY, nec::AXIS_RSTICKY, -1.0),
                ];
                for (new, old, code, multiplier) in axes {
                    if new != old {
                        let _ = tx.send(WgiEvent::new(
                            controller.clone(),
                            EventType::AxisValueChanged(
                                (multiplier * new * i32::MAX as f64) as i32,
                                code,
                            ),
                        ));
                    }
                }

                for (current_button, ev_code) in WGI_TO_GILRS_BUTTON_MAP {
                    if (new.Buttons & current_button) != (old.Buttons & current_button) {
                        let _ = match new.Buttons & current_button != GamepadButtons::None {
                            true => tx.send(WgiEvent::new(
                                controller.clone(),
                                EventType::ButtonPressed(ev_code),
                            )),
                            false => tx.send(WgiEvent::new(
                                controller.clone(),
                                EventType::ButtonReleased(ev_code),
                            )),
                        };
                    }
                }
            }
            (a, b) => {
                warn!(
                    "WGI Controller changed from gamepad: {} to gamepad: {}. Could not compare \
                     last update.",
                    a.is_gamepad(),
                    b.is_gamepad()
                );
                #[cfg(debug_assertions)]
                panic!(
                    "Controllers shouldn't change type between updates, likely programmer error"
                );
            }
        }
    }

    fn is_gamepad(&self) -> bool {
        matches!(self, Reading::Gamepad(_))
    }
}

/// Project Avalanche patch T31: a controller as Windows.Gaming.Input gives it (the fields were `Gamepad`'s).
#[derive(Debug)]
struct WgiDevice {
    /// This is the generic controller handle without any mappings
    /// https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.rawgamecontroller
    raw_game_controller: RawGameController,
    /// An ID for this device that will survive disconnects and restarts.
    /// [NonRoamableIds](https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.rawgamecontroller.nonroamableid)
    ///
    /// Changes if plugged into a different port and is not the same between different applications
    /// or PCs.
    non_roamable_id: HSTRING,
    /// If the controller has a [Gamepad](https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.gamepad?view=winrt-22621)
    /// mapping, this is used to access the mapped values.
    wgi_gamepad: Option<WgiGamepad>,
}

/// Project Avalanche patch T31: what reads a gamepad.
#[derive(Debug)]
enum Device {
    Wgi(WgiDevice),
    Sdl(Arc<Pad>),
}

#[derive(Debug)]
pub struct Gamepad {
    id: u32,
    name: String,
    uuid: Uuid,
    is_connected: bool,
    device: Device,
    axes: Option<Vec<EvCode>>,
    buttons: Option<Vec<EvCode>>,
}

impl Gamepad {
    fn new(id: u32, raw_game_controller: RawGameController) -> Result<Gamepad, PlatformError> {
        let is_connected = true;

        let non_roamable_id = raw_game_controller
            .NonRoamableId()
            .map_err(|e| PlatformError::Other(Box::new(e)))?;

        // See if we can cast this to a windows definition of a gamepad
        let wgi_gamepad = WgiGamepad::FromGameController(&raw_game_controller).ok();
        let name = match raw_game_controller.DisplayName() {
            Ok(hstring) => hstring.to_string_lossy(),
            Err(_) => "unknown".to_string(),
        };

        let uuid = match wgi_gamepad.is_some() {
            true => Uuid::nil(),
            false => {
                // SDL uses the SDL_HARDWARE_BUS_BLUETOOTH bustype for IsWireless devices:
                // https://github.com/libsdl-org/SDL/blob/294ccba0a23b37fffef62189423444f93732e565/src/joystick/windows/SDL_windows_gaming_input.c#L335-L338
                // In my testing though, it caused my controllers to not find mappings.
                // SDL only uses their WGI implementation for UWP apps so I guess it hasn't been
                // used enough for people to submit mappings with the different bustype.
                // Project Avalanche patch T25: the GUID is built in `crate::wgi_reading`, unchanged.
                raw_controller_guid(
                    raw_game_controller.HardwareVendorId().unwrap_or(0),
                    raw_game_controller.HardwareProductId().unwrap_or(0),
                )
            }
        };

        // Project Avalanche patch T31: the log says which source reads the gamepad.
        let ids = controller_id(&raw_game_controller);
        info!(
            "{name} ({:04x}:{:04x}): read with Windows.Gaming.Input ({})",
            ids.vendor,
            ids.product,
            match wgi_gamepad.is_some() {
                true => "Gamepad",
                false => "RawGameController",
            }
        );
        let mut gamepad = Gamepad {
            id,
            name,
            uuid,
            is_connected,
            device: Device::Wgi(WgiDevice {
                raw_game_controller,
                non_roamable_id,
                wgi_gamepad,
            }),
            axes: None,
            buttons: None,
        };

        gamepad.collect_axes_and_buttons();

        Ok(gamepad)
    }

    /// Project Avalanche patch T31: a gamepad SDL has open. As a `Gamepad` of WGI's it has gilrs' own codes and no
    /// UUID, which gilrs' default mapping reads.
    fn of_sdl(id: u32, pad: Arc<Pad>) -> Gamepad {
        Gamepad {
            id,
            name: pad.name.clone(),
            uuid: Uuid::nil(),
            is_connected: true,
            axes: Some(sdl_pads::AXES.iter().map(|(_, code)| code.0).collect()),
            buttons: Some(sdl_pads::BUTTONS.iter().map(|(_, code)| code.0).collect()),
            device: Device::Sdl(pad),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    pub fn vendor_id(&self) -> Option<u16> {
        match &self.device {
            Device::Wgi(device) => device.raw_game_controller.HardwareVendorId().ok(),
            Device::Sdl(pad) => Some(pad.id.vendor),
        }
    }

    pub fn product_id(&self) -> Option<u16> {
        match &self.device {
            Device::Wgi(device) => device.raw_game_controller.HardwareProductId().ok(),
            Device::Sdl(pad) => Some(pad.id.product),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.is_connected
    }

    pub fn power_info(&self) -> PowerInfo {
        self.power_info_err().unwrap_or(PowerInfo::Unknown)
    }

    /// Using this function so we can easily map errors to unknown
    fn power_info_err(&self) -> windows::core::Result<PowerInfo> {
        let raw_game_controller = match &self.device {
            Device::Wgi(device) => &device.raw_game_controller,
            Device::Sdl(pad) => return Ok(pad.power()),
        };
        if !raw_game_controller.IsWireless()? {
            return Ok(PowerInfo::Wired);
        }
        let report: BatteryReport = raw_game_controller.TryGetBatteryReport()?;
        let status: BatteryStatus = report.Status()?;

        let power_info = match status {
            BatteryStatus::Discharging | BatteryStatus::Charging => {
                let full = report.FullChargeCapacityInMilliwattHours()?.GetInt32()? as f32;
                let remaining = report.RemainingCapacityInMilliwattHours()?.GetInt32()? as f32;
                let percent: u8 = ((remaining / full) * 100.0) as u8;
                match status {
                    _ if percent == 100 => PowerInfo::Charged,
                    BatteryStatus::Discharging => PowerInfo::Discharging(percent),
                    BatteryStatus::Charging => PowerInfo::Charging(percent),
                    _ => unreachable!(),
                }
            }
            BatteryStatus::NotPresent => PowerInfo::Wired,
            BatteryStatus::Idle => PowerInfo::Charged,
            BatteryStatus(_) => PowerInfo::Unknown,
        };
        Ok(power_info)
    }

    pub fn is_ff_supported(&self) -> bool {
        match &self.device {
            Device::Wgi(device) => {
                device.wgi_gamepad.is_some()
                    && device
                        .raw_game_controller
                        .ForceFeedbackMotors()
                        .ok()
                        .map(|motors| motors.First())
                        .is_some()
            }
            Device::Sdl(pad) => pad.rumbles,
        }
    }

    pub fn ff_device(&self) -> Option<FfDevice> {
        Some(match &self.device {
            Device::Wgi(device) => FfDevice::new(self.id, device.wgi_gamepad.clone()),
            Device::Sdl(pad) => FfDevice::of_sdl(self.id, pad.clone()),
        })
    }

    pub fn buttons(&self) -> &[EvCode] {
        match &self.buttons {
            None => &native_ev_codes::BUTTONS,
            Some(buttons) => buttons,
        }
    }

    pub fn axes(&self) -> &[EvCode] {
        match &self.axes {
            None => &native_ev_codes::AXES,
            Some(axes) => axes,
        }
    }

    pub(crate) fn axis_info(&self, nec: EvCode) -> Option<&AxisInfo> {
        let device = match &self.device {
            Device::Wgi(device) => device,
            Device::Sdl(_) => return sdl_pads::axis_info(crate::EvCode(nec)),
        };
        // If it isn't a Windows "Gamepad" then return what we want SDL mappings to be able to use
        if device.wgi_gamepad.is_none() {
            return match nec.kind {
                EvCodeKind::Button => None,
                EvCodeKind::Axis => Some(&AxisInfo {
                    min: i16::MIN as i32,
                    max: i16::MAX as i32,
                    deadzone: None,
                }),
                EvCodeKind::Switch => Some(&AxisInfo {
                    min: -1,
                    max: 1,
                    deadzone: None,
                }),
            };
        }

        // For Windows Gamepads, the triggers are 0.0 to 1.0 and the thumbsticks are -1.0 to 1.0
        // https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input.gamepadreading#fields
        // Since Gilrs processes axis data as integers, the input has already been multiplied by
        // i32::MAX in the joy_value method.
        match nec {
            native_ev_codes::AXIS_LT2 | native_ev_codes::AXIS_RT2 => Some(&AxisInfo {
                min: 0,
                max: i32::MAX,
                deadzone: None,
            }),
            _ => Some(&AxisInfo {
                min: i32::MIN,
                max: i32::MAX,
                deadzone: None,
            }),
        }
    }

    /// For a raw controller of WGI's.
    fn collect_axes_and_buttons(&mut self) {
        let raw_game_controller = match &self.device {
            Device::Wgi(device) if device.wgi_gamepad.is_none() => &device.raw_game_controller,
            _ => return,
        };
        let axis_count = raw_game_controller.AxisCount().unwrap() as u32;
        let button_count = raw_game_controller.ButtonCount().unwrap() as u32;
        let switch_count = raw_game_controller.SwitchCount().unwrap() as u32;
        self.buttons = Some(
            (0..button_count)
                .map(|index| EvCode {
                    kind: EvCodeKind::Button,
                    index,
                })
                .collect(),
        );
        self.axes = Some(
            (0..axis_count)
                .map(|index| EvCode {
                    kind: EvCodeKind::Axis,
                    index,
                })
                .chain(
                    // Treat switches as two axes
                    (0..switch_count).flat_map(|index| {
                        [
                            EvCode {
                                kind: EvCodeKind::Switch,
                                index: index * 2,
                            },
                            EvCode {
                                kind: EvCodeKind::Switch,
                                index: (index * 2) + 1,
                            },
                        ]
                    }),
                )
                .collect(),
        );
    }
}

#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
enum EvCodeKind {
    Button = 0,
    Axis,
    Switch,
}

impl Display for EvCodeKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            EvCodeKind::Button => "Button",
            EvCodeKind::Axis => "Axis",
            EvCodeKind::Switch => "Switch",
        }
        .fmt(f)
    }
}

#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct EvCode {
    kind: EvCodeKind,
    index: u32,
}

impl EvCode {
    pub fn into_u32(self) -> u32 {
        ((self.kind as u32) << 16) | self.index
    }
}

impl Display for EvCode {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        write!(f, "{}({})", self.kind, self.index)
    }
}

pub mod native_ev_codes {
    use super::{EvCode, EvCodeKind};

    pub const AXIS_LSTICKX: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 0,
    };
    pub const AXIS_LSTICKY: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 1,
    };
    pub const AXIS_RSTICKX: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 2,
    };
    pub const AXIS_LT2: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 3,
    };
    pub const AXIS_RT2: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 4,
    };
    pub const AXIS_RSTICKY: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 5,
    };
    pub const AXIS_RT: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 6,
    };
    pub const AXIS_LT: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 7,
    };
    pub const AXIS_LEFTZ: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 8,
    };
    pub const AXIS_RIGHTZ: EvCode = EvCode {
        kind: EvCodeKind::Axis,
        index: 9,
    };

    pub const AXIS_DPADX: EvCode = EvCode {
        kind: EvCodeKind::Switch,
        index: 0,
    };
    pub const AXIS_DPADY: EvCode = EvCode {
        kind: EvCodeKind::Switch,
        index: 1,
    };

    pub const BTN_WEST: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 0,
    };
    pub const BTN_SOUTH: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 1,
    };
    pub const BTN_EAST: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 2,
    };
    pub const BTN_NORTH: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 3,
    };
    pub const BTN_LT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 4,
    };
    pub const BTN_RT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 5,
    };
    pub const BTN_LT2: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 6,
    };
    pub const BTN_RT2: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 7,
    };
    pub const BTN_SELECT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 8,
    };
    pub const BTN_START: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 9,
    };
    pub const BTN_LTHUMB: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 10,
    };
    pub const BTN_RTHUMB: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 11,
    };
    pub const BTN_MODE: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 12,
    };
    pub const BTN_C: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 13,
    };
    pub const BTN_Z: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: 14,
    };

    // The DPad for DS4 controllers is a hat/switch that gets mapped to the DPad native event
    // code buttons. These "buttons" don't exist on the DS4 controller, so it doesn't matter
    // what the index is, but if it overlaps with an existing button it will send the event
    // for the overlapping button as a dpad button instead of unknown.
    // By using a large index it should avoid this.
    pub const BTN_DPAD_UP: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX - 3,
    };
    pub const BTN_DPAD_RIGHT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX - 2,
    };
    pub const BTN_DPAD_DOWN: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX - 1,
    };
    pub const BTN_DPAD_LEFT: EvCode = EvCode {
        kind: EvCodeKind::Button,
        index: u32::MAX,
    };

    pub(super) static BUTTONS: [EvCode; 14] = [
        BTN_WEST,
        BTN_SOUTH,
        BTN_EAST,
        BTN_NORTH,
        BTN_LT,
        BTN_RT,
        BTN_SELECT,
        BTN_START,
        BTN_LTHUMB,
        BTN_RTHUMB,
        BTN_DPAD_UP,
        BTN_DPAD_RIGHT,
        BTN_DPAD_DOWN,
        BTN_DPAD_LEFT,
    ];

    pub(super) static AXES: [EvCode; 6] = [
        AXIS_LSTICKX,
        AXIS_LSTICKY,
        AXIS_RSTICKX,
        AXIS_LT2,
        AXIS_RT2,
        AXIS_RSTICKY,
    ];
}
