// PORT(choice): a player in a Global Event's level changes between riding and watching (`watch`) from the pause menu.
// The service is asked first (`watchEvent`; `joinEvent` for a player who has not entered the event, who pays its entry
// fee then, as on the drop screen, and has it back when refused); on its yes the level starts over as the game's
// restart does, whose cleanup ends the one and whose start begins the other. A heat under way takes nobody in: the
// service puts a watcher who rides into one that has not started. The console had no spectator.

use ssx_ridernet_proto::liveevents::{EventRequest, JoinEvent};
use ssx_ridernet_proto::online::{self, Pending, Status};
use ssx_ridernet_proto::spectate::{WatchEvent, WatchRequest};

use super::watch::Watch;
use super::{LiveEvents, Message, Parts, fee};
use crate::game::fe::ava::spectate::{Entry, Part, offer, say};
use crate::game::fe::globe::live::{GlobalDrop, global_drop};
use crate::game::fe::pause;

#[derive(Debug, Default)]
pub struct Switch {
    asked: Option<Pending<WatchEvent>>,
    /// The join on its way is a watcher's who rides, and the fee it paid.
    pub(super) joining: bool,
    fee: i32,
    /// The level's next start: a watcher's, or a rider's.
    to: Option<bool>,
    pub(super) restart: bool,
    pub(super) said: Option<&'static str>,
    /// The player rode in this level: another ride of it is a restart's.
    pub(super) rode: bool,
    /// The service answered this start of the level (`LiveEvents::ready` goes again with the event's next table).
    begun: bool,
}

impl Switch {
    fn busy(&self) -> bool {
        self.asked.is_some() || self.joining || self.to.is_some()
    }
}

impl LiveEvents {
    pub fn switch(&mut self, p: &mut Parts<'_>, watch: bool, fee: i32) {
        let Some(event) = self.event().filter(|_| self.in_event_level && !self.switch.busy()) else { return };
        if watch == self.watch.on {
            return;
        }
        if watch {
            match online::send::<WatchEvent>(p.online, &WatchRequest { event, rider: None }) {
                Ok(pending) => self.switch.asked = Some(pending),
                Err(e) => {
                    self.notes.push(format!("liveevents: watch (switch) not sent: {e}"));
                    self.switch.said = Some("TXT_AVA_SPECTATE_REFUSED");
                }
            }
        } else if self.has_entered() {
            self.start_over(false);
        } else {
            match online::send::<JoinEvent>(p.online, &EventRequest { event }) {
                Ok(pending) => {
                    if fee > 0 {
                        fee::credit(p.profile, p.values, fee.saturating_neg(), true, true);
                    }
                    self.requests.join = Some(pending);
                    (self.switch.joining, self.switch.fee) = (true, fee);
                }
                Err(e) => {
                    self.notes.push(format!("liveevents: join (switch) not sent: {e}"));
                    self.switch.said = Some("TXT_AVA_SPECTATE_NO_ENTRY");
                }
            }
        }
    }

    /// The event was entered: its entry is paid.
    pub(super) fn has_entered(&self) -> bool {
        self.record.as_ref().is_some_and(|r| r.joined || self.entered == Some(r.event))
    }

    fn start_over(&mut self, watch: bool) {
        if self.in_event_level {
            (self.switch.to, self.switch.restart) = (Some(watch), true);
        }
    }

    pub(super) fn switch_poll(&mut self, p: &mut Parts<'_>) {
        let Some(Status::Ready(end)) = self.switch.asked.map(|r| r.poll(p.online)) else { return };
        self.switch.asked = None;
        match end {
            Ok(_) => self.start_over(true),
            Err(e) => {
                self.notes.push(format!("liveevents: watch (switch) refused: {e}"));
                self.switch.said = Some("TXT_AVA_SPECTATE_REFUSED");
            }
        }
    }

    pub(super) fn switch_joined(&mut self, p: &mut Parts<'_>, ok: bool) {
        let fee = std::mem::take(&mut self.switch.fee);
        if ok {
            if fee > 0 {
                // (a paid entry is on the disk before the ride, as the drop screen's is and a charged ride's 0x82422558)
                self.messages.push(Message::Save);
            }
            return self.start_over(false);
        }
        if fee > 0 {
            fee::credit(p.profile, p.values, fee, false, true);
        }
        self.switch.said = Some("TXT_AVA_SPECTATE_NO_ENTRY");
    }

    /// The level's cleanup is done: what its next start is.
    pub(super) fn switch_apply(&mut self) {
        if let Some(on) = self.switch.to.take() {
            self.watch = Watch::begun(on);
            self.switch.begun = false;
            // (a watcher's first ride of the level is no restart: it costs what a ride from the menus costs)
            self.charge &= !on && self.switch.rode;
        }
    }

    /// The level is left: a join still on its way ends as it is answered.
    pub(super) fn switch_left(&mut self) {
        let s = &mut self.switch;
        *s = Switch { joining: s.joining, fee: s.fee, ..Switch::default() };
    }
}

impl crate::game::GameUi {
    /// Every frame of a level: the pause menu's Spectate or Ride of a Global Event, and the player's pick.
    pub fn live_switch(&mut self) {
        let Some(fe) = self.fe.as_mut().filter(|f| !f.network_session) else { return };
        let live = &mut self.live_events;
        if fe.game_mode != 3 || !live.in_event_level {
            fe.ava.spectate.watching = false;
            return offer(fe, Part::None, Entry::Free);
        }
        if let Some(key) = live.switch.said.take() {
            say(fe, self.loc.text(key));
        }
        if std::mem::take(&mut live.switch.restart) {
            self.fe_call(pause::do_restart);
            return;
        }
        let drop = fe.current_drop;
        let record = live.record.as_ref();
        let head_to_head = record.is_some_and(|r| live.h2h_record(r));
        let cost = record.map_or(0, |r| i32::try_from(r.fee()).unwrap_or(i32::MAX));
        let bank = crate::game::bank::word(fe.profile.credits());
        let status = fe.career.event(drop).map_or(0, |e| e.custom_status);
        let choice = global_drop(head_to_head, live.has_entered(), cost, bank, status, 1);
        let entry = match choice {
            GlobalDrop::NotEnoughMoney => Entry::TooPoor(cost),
            GlobalDrop::Equip { fee } if fee > 0 => Entry::Fee(fee),
            _ => Entry::Free,
        };
        live.switch.begun |= live.ready;
        fe.ava.spectate.watching = live.watch.on;
        let open = live.switch.begun && !live.switch.busy() && !live.watch.ended;
        // (in the event's last minute the game starts no ride of it over, and no other begins)
        let part = match (open, live.watch.on) {
            (true, false) => Part::Rider { run: !live.ended },
            (true, true) if choice != GlobalDrop::CustomPending && pause::restart_allowed(fe, &self.values) => {
                Part::Watcher { next: false }
            }
            _ => Part::None,
        };
        offer(fe, part, entry);
        if let Some(watch) = fe.ava.spectate.take_wish() {
            let fee = if let Entry::Fee(fee) = entry { fee } else { 0 };
            fe.note(format!("live events: the player chooses to {}", if watch { "watch" } else { "ride" }));
            super::front::with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| {
                live.switch(p, watch, fee);
            });
        }
    }
}
