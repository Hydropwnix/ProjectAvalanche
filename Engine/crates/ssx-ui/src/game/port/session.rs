use crate::game::fe::ava::session::chat::channels::Channel;
use crate::game::fe::ava::session::{ChatIn, ChatOut, SessionPlayer, chat};

impl crate::game::GameUi {
    pub fn session_begin(&mut self, server: &str, max_players: Option<u16>) {
        self.fe_call(chat::close_entries);
        if let Some(fe) = self.fe.as_mut() {
            fe.ava.session.begin(server, max_players);
        }
    }

    pub fn session_end(&mut self) {
        self.fe_call(chat::close_entries);
        let Some(fe) = self.fe.as_mut() else { return };
        if fe.ava.session.chat.up {
            self.nav.raise(chat::DISABLE);
        }
        fe.ava.session.end();
    }

    pub fn session_level(&mut self, place: Option<bool>) {
        let Some(fe) = self.fe.as_mut() else { return };
        let up = place.is_some();
        if !fe.ava.session.active {
            return;
        }
        if let Some(beside) = place {
            chat::set_beside(fe, beside, !self.display.widescreen);
        }
        if fe.ava.session.chat.up == up {
            return;
        }
        fe.ava.session.chat.up = up;
        fe.note(format!("chat: the layer {}", if up { "comes (the level is up)" } else { "goes" }));
        if up {
            if fe.ava.session.launch_notice.is_some() {
                fe.note("chat: the launch's notice is said (the low-survival warning)");
            }
            let now = fe.time;
            chat::level_shown(fe, now);
        } else {
            self.fe_call(chat::close_entries);
        }
        self.nav.raise(if up { chat::ENABLE } else { chat::DISABLE });
    }

    pub fn session_players(&mut self, players: Vec<SessionPlayer>) {
        if let Some(fe) = self.fe.as_mut()
            && fe.ava.session.active
        {
            fe.ava.session.set_players(players);
            let (now, glyphs) = (fe.time, fe.ava.glyphs.as_ref());
            fe.ava.session.tell_riders(now, |name| crate::game::fe::ava::spoken(name, glyphs));
        }
    }

    pub fn session_chat(&mut self, items: Vec<ChatIn>, enabled: Option<bool>) {
        let Some(fe) = self.fe.as_mut() else { return };
        if !fe.ava.session.active {
            return;
        }
        if let Some(server) = fe.ava.session.chat.channels.get_mut(Channel::Server)
            && server.enabled.is_none()
        {
            server.enabled = enabled;
        }
        if !items.is_empty() {
            chat::receive(fe, &mut self.loc, items);
        }
    }

    pub fn take_chat_out(&mut self) -> Vec<ChatOut> {
        let out = self.fe.as_mut().map(|f| f.ava.session.chat.take_out(&[Channel::Server])).unwrap_or_default();
        out.into_iter().map(|(_, line)| line).collect()
    }

    pub fn session_rounds(&mut self, mode: Option<ssx_net_proto::Mode>) {
        if let Some(fe) = self.fe.as_mut()
            && fe.ava.session.active
            && fe.ava.session.rounds != mode
        {
            fe.ava.session.rounds = mode;
            fe.ava.session.list.dirty = true;
        }
    }

    pub fn session_banner(&mut self, text: &str) {
        let Some(fe) = self.fe.as_mut() else { return };
        if fe.ava.session.active && fe.ava.session.banner != text {
            fe.ava.session.banner = text.to_string();
        }
    }
}
