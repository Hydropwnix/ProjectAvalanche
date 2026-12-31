// Project Avalanche patch T31 (Engine/vendor/PATCHES.md): which of the Windows backend's two sources offers a gamepad
// both can see. Windows.Gaming.Input (WGI) lists every controller, SDL opens the ones of `crate::sdl_pads`. A listed
// controller of WGI's is held back while SDL has it or may still take it, so no gamepad is read twice, and offered when
// SDL does not take it (its HID device cannot be opened, its driver is switched off, SDL did not start), so none is
// lost. Kept apart from the backend so that the tests run on every platform.

use std::time::{Duration, Instant};

use crate::sdl_pads::Id;

// PORT(choice): WGI offers a listed controller when SDL has looked for new devices 2 s or more after WGI showed it and
// still has not taken it. SDL looks when Windows tells it of a device, in the same moments; 2 s is the later of the two
// times after which SDL's own Windows joystick driver looks again "to ensure all APIs have updated status"
// (SDL_windowsjoystick.c:104-106, SDL 3.4.20). Only a pad SDL cannot open waits that long. The console had one source.
pub(crate) const GRACE: Duration = Duration::from_secs(2);

/// A controller of WGI's: its id there (`NonRoamableId`), its vendor and product, and the controller itself.
#[derive(Clone, Debug)]
pub(crate) struct Controller<K, C> {
    pub key: K,
    pub id: Id,
    pub controller: C,
}

#[derive(Debug)]
struct Held<K, C> {
    controller: Controller<K, C>,
    /// When WGI showed it, or SDL gave it back.
    since: Instant,
    offered: bool,
}

/// What WGI has to report about a listed controller.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change<C> {
    Connected(C),
    Disconnected(C),
}

#[derive(Debug)]
enum Sdl {
    /// It runs; when its last finished look for devices had begun.
    Runs(Option<Instant>),
    /// It did not start or has ended: every controller is WGI's.
    Off,
}

#[derive(Debug)]
pub(crate) struct Arbiter<K, C> {
    listed: Vec<Id>,
    held: Vec<Held<K, C>>,
    /// The gamepads SDL has open: SDL's number and the ids WGI may show them under.
    sdl_pads: Vec<(u32, Vec<Id>)>,
    sdl: Sdl,
}

impl<K: Clone + PartialEq, C: Clone> Arbiter<K, C> {
    /// `listed`: the gamepads SDL may open (`sdl_pads::listed`); SDL is about to start.
    pub(crate) fn new(listed: Vec<Id>) -> Self {
        Arbiter { listed, held: Vec::new(), sdl_pads: Vec::new(), sdl: Sdl::Runs(None) }
    }

    /// Whether a controller is one SDL may read. WGI reports the others as it finds them, without the arbiter.
    pub(crate) fn is_listed(&self, id: Id) -> bool {
        self.listed.contains(&id)
    }

    /// Whether WGI reads the listed controller `key`.
    pub(crate) fn offers(&self, key: &K) -> bool {
        self.held.iter().any(|h| h.offered && h.controller.key == *key)
    }

    fn sdl_has(&self, id: Id) -> bool {
        self.sdl_pads.iter().any(|(_, ids)| ids.contains(&id))
    }

    /// WGI lists its controllers (`seen`: the listed ones among them) at `now`: what it has to report. Two gamepads of
    /// one product cannot be told apart between WGI and SDL, so while SDL has one of them WGI offers none.
    pub(crate) fn wgi_lists(&mut self, now: Instant, seen: &[Controller<K, C>]) -> Vec<Change<C>> {
        let mut changes = Vec::new();
        self.held.retain(|h| {
            let there = seen.iter().any(|c| c.key == h.controller.key);
            if !there && h.offered {
                changes.push(Change::Disconnected(h.controller.controller.clone()));
            }
            there
        });
        for controller in seen {
            if !self.held.iter().any(|h| h.controller.key == controller.key) {
                self.held.push(Held { controller: controller.clone(), since: now, offered: false });
            }
        }
        for i in 0..self.held.len() {
            let Held { controller, since, offered } = &self.held[i];
            let looked = match self.sdl {
                Sdl::Runs(looked) => looked.is_some_and(|began| began.saturating_duration_since(*since) >= GRACE),
                Sdl::Off => true,
            };
            if !offered && looked && !self.sdl_has(controller.id) {
                changes.push(Change::Connected(controller.controller.clone()));
                self.held[i].offered = true;
            }
        }
        changes
    }

    /// SDL has opened a gamepad: the controllers WGI offered under one of its ids, which now disconnect there.
    pub(crate) fn sdl_opened(&mut self, instance: u32, ids: Vec<Id>) -> Vec<C> {
        let mut back = Vec::new();
        for h in self.held.iter_mut().filter(|h| ids.contains(&h.controller.id)) {
            if std::mem::take(&mut h.offered) {
                back.push(h.controller.controller.clone());
            }
        }
        self.sdl_pads.push((instance, ids));
        back
    }

    /// SDL has closed a gamepad at `now`: it is most likely gone. If WGI still lists it, SDL gets its time again.
    pub(crate) fn sdl_closed(&mut self, now: Instant, instance: u32) {
        let Some(i) = self.sdl_pads.iter().position(|(pad, _)| *pad == instance) else { return };
        let (_, ids) = self.sdl_pads.swap_remove(i);
        for h in self.held.iter_mut().filter(|h| ids.contains(&h.controller.id)) {
            h.since = now;
        }
    }

    /// SDL has finished a look for devices that began at `began`. Opening a pad is part of the look and can take a
    /// second, so the look's end alone says nothing about a controller that came meanwhile.
    pub(crate) fn sdl_looked(&mut self, began: Instant) {
        if let Sdl::Runs(looked) = &mut self.sdl {
            *looked = Some(began);
        }
    }

    /// SDL did not start or has ended.
    pub(crate) fn sdl_ended(&mut self) {
        self.sdl = Sdl::Off;
        self.sdl_pads.clear();
    }
}

#[cfg(test)]
#[path = "sdl_arbiter_tests.rs"]
mod tests;
