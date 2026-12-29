use ssx_ridernet_proto::chat::Body;

use super::{Heard, Place};
use crate::game::GameUi;
use crate::game::event_riders::glue::{greet, told};
use crate::game::event_riders::said::What;
use crate::game::fe::ava::hud_layout::EXAMPLES_ON;
use crate::game::fe::ava::session::chat::channels::Channel;
use crate::game::fe::ava::session::{ChatOut, chat};
use crate::game::fe::screens::id;
use crate::game::ridernet_social::glue::muted_text;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    up: bool,
    heat: bool,
    event: Option<ssx_ridernet_proto::liveevents::EventId>,
}

impl GameUi {
    pub(crate) fn ridernet_chat_frame(&mut self) {
        let place = self.ridernet_chat_place();
        let ridernet = self.ridernet.get();
        let me = ridernet.me().map(|m| m.id);
        let notifications = ridernet.notifications().clone();
        let heard = self.ridernet_chat.frame(ridernet.online(), &notifications, place, self.ridernet_chat_clock);
        let open = self.ridernet_chat.open();
        self.ridernet_chat_layer(open);
        if open.is_none() {
            return;
        }
        let Some(fe) = self.fe.as_mut() else { return };
        for item in heard {
            let now = fe.time;
            let notice = |fe: &mut crate::game::fe::FrontEnd, text: String| fe.ava.session.chat.notice(text, now);
            match item {
                Heard::Here(room, riders) => told(fe, room, What::Here, &riders),
                Heard::Changed { room, joined, left } => {
                    told(fe, room, What::Joined, &joined);
                    told(fe, room, What::Left, &left);
                }
                Heard::Line(line) => {
                    let own = me == Some(line.line.from);
                    chat::receive_room(fe, &mut self.loc, &line, own);
                }
                Heard::Removed(line) => fe.ava.session.chat.remove_room(line),
                Heard::TooFast(wait) => {
                    if let Some(channel) = fe.ava.session.own_channel() {
                        chat::flood(fe, &mut self.loc, &[channel], wait);
                    }
                }
                Heard::Busy(wait) => {
                    let text = self.loc.format("TXT_AVA_RNCHAT_BUSY", &[&wait.div_ceil(1000).max(1).to_string()]);
                    notice(fe, text);
                }
                Heard::Muted(muted) => {
                    let text = muted_text(fe, &mut self.loc, &muted);
                    notice(fe, text);
                }
                Heard::Off => notice(fe, self.loc.text("TXT_AVA_RNCHAT_OFF")),
                Heard::Full => notice(fe, self.loc.text("TXT_AVA_RNCHAT_FULL")),
                Heard::NotSent => notice(fe, self.loc.text("TXT_AVA_RNCHAT_NOT_SENT")),
                Heard::Heat => notice(fe, self.loc.text("TXT_AVA_RNCHAT_HEAT")),
                Heard::Event => notice(fe, self.loc.text("TXT_AVA_RNCHAT_EVENT")),
            }
        }
        self.ridernet_chat_out();
    }

    fn ridernet_chat_place(&mut self) -> Option<Place> {
        let fe = self.fe.as_ref()?;
        let on = fe.ava.options.kept.ridernet_chat && !fe.ava.session.active;
        let live = &self.live_events;
        let there = fe.game_mode == 3
            && (live.in_event_level
                || matches!(fe.screen, id::GLOBAL_DROP | id::EQUIPMENT | id::EQUIPMENT_INVENTORY | id::LOADING));
        if !on || !there || !live.shown || self.ridernet.get().me().is_none() {
            return None;
        }
        let live = &self.live_events;
        let event = live.entered_event()?;
        Some(Place { event, heat: live.riding_heat() })
    }

    fn ridernet_chat_layer(&mut self, open: Option<ssx_ridernet_proto::liveevents::EventId>) {
        let before = self.ridernet_chat.layer;
        let menus = self.chat_in_menus(before.up);
        let in_heat = self.ridernet_chat.in_heat;
        let Some(fe) = self.fe.as_mut() else { return };
        let (ours, social) = (!fe.ava.session.active, fe.ava.social.on);
        let there = social || open.is_some() && self.live_events.in_event_level;
        let beside = chat::place(fe).filter(|_| ours && there);
        let menus = ours && social && beside.is_none() && menus;
        let up = beside.is_some() || menus;
        if let Some(beside) = beside {
            chat::set_beside(fe, beside, !self.display.widescreen);
        } else if menus {
            chat::set_menu(fe, !self.display.widescreen);
        }
        self.ridernet_chat.layer = Layer { up, heat: in_heat, event: open };
        if before == self.ridernet_chat.layer {
            return;
        }
        let now = fe.time;
        if before.up && !up {
            if ours {
                self.fe_call(chat::close_entries);
            }
            self.nav.raise(chat::DISABLE);
            if self.hud_editor_open() {
                self.nav.raise(EXAMPLES_ON);
            }
        }
        let Some(fe) = self.fe.as_mut() else { return };
        if ours {
            let session = &mut fe.ava.session;
            if before.event != open {
                session.leave_room();
            }
            (session.ridernet, session.heat) = (open.is_some(), in_heat);
            session.chat.up = up;
            session.chat.menu &= up;
            session.chat.dirty = true;
        }
        chat::offer(fe);
        if ours && up && !before.up && !menus {
            chat::over_hud(fe, now);
            greet(fe);
        }
        if up && !before.up {
            fe.note(format!("chat: RiderNet's layer comes{}", if menus { " (the menus)" } else { "" }));
            self.nav.raise(chat::ENABLE);
        }
    }

    fn ridernet_chat_out(&mut self) {
        let Some(fe) = self.fe.as_mut() else { return };
        let out = fe.ava.session.chat.take_out(&[Channel::Event, Channel::Heat]);
        let online = self.ridernet.get().online();
        let mut unsent = false;
        for (_, line) in out {
            let body = match line {
                ChatOut::Text(text) => Body::Text(text),
                ChatOut::Quick(index) => Body::Quick(index),
            };
            unsent |= !self.ridernet_chat.say(online, body);
        }
        if unsent {
            let (text, now) = (self.loc.text("TXT_AVA_RNCHAT_NOT_SENT"), fe.time);
            fe.ava.session.chat.notice(text, now);
        }
    }

    pub fn ridernet_chat_up(&self) -> bool {
        self.ridernet_chat.layer.up
    }
}
