//! The host's side of a network session's in-level screens (`crate::game::fe::ava::session`): what the game's network
//! session tells them (the session, its players, the chat's lines, the level being up) and what it takes from them
//! (the player's lines, whether the chat holds the ride's pads, the chat's keys).

use crate::game::fe::ava::session::chat::channels::Channel;
use crate::game::fe::ava::session::viewing::{Guide, Viewing};
use crate::game::fe::ava::session::{ChatIn, ChatOut, SessionPlayer, chat};

impl crate::game::GameUi {
    /// A session begins (its join granted): the server's name and its player count, nothing of the last kept.
    pub fn session_begin(&mut self, server: &str, max_players: Option<u16>) {
        // (RiderNet's chat in the menus gives way to the session's: `ridernet_chat::glue`)
        self.fe_call(chat::close_entries);
        if let Some(fe) = self.fe.as_mut() {
            fe.ava.session.begin(server, max_players);
        }
    }

    /// The session is over (shown and left): an open chat entry is withdrawn, the chat layer goes if it is up.
    pub fn session_end(&mut self) {
        self.fe_call(chat::close_entries);
        let Some(fe) = self.fe.as_mut() else { return };
        if fe.ava.session.chat.up {
            self.nav.raise(chat::DISABLE);
        }
        fe.ava.session.end();
    }

    /// The session's level and its HUD are up or not: the chat layer comes and goes with them; as it comes, the launch's
    /// notice is said on it (`chat::level_shown`).
    pub fn session_level(&mut self, place: Option<bool>) {
        let Some(fe) = self.fe.as_mut() else { return };
        let up = place.is_some();
        // (outside a session the layer is RiderNet's: `ridernet_chat::glue`)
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

    /// The players of this client's instance (every frame; the Players screen is made again when they change, the chat
    /// tells who came and who went).
    pub fn session_players(&mut self, players: Vec<SessionPlayer>) {
        if let Some(fe) = self.fe.as_mut()
            && fe.ava.session.active
        {
            fe.ava.session.set_players(players);
            let (now, glyphs) = (fe.time, fe.ava.glyphs.as_ref());
            fe.ava.session.tell_riders(now, |name| crate::game::fe::ava::spoken(name, glyphs));
        }
    }

    /// The chat's lines and refusals of this frame, and the server's word on whether its chat is on.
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

    /// The player's lines to send to the session's server, in order.
    pub fn take_chat_out(&mut self) -> Vec<ChatOut> {
        let out = self.fe.as_mut().map(|f| f.ava.session.chat.take_out(&[Channel::Server])).unwrap_or_default();
        out.into_iter().map(|(_, line)| line).collect()
    }

    /// The session's round mode (phase 3; none: freeride): the Players screen's places and values, the results' stay.
    pub fn session_rounds(&mut self, mode: Option<ssx_net_proto::Mode>) {
        if let Some(fe) = self.fe.as_mut()
            && fe.ava.session.active
            && fe.ava.session.rounds != mode
        {
            fe.ava.session.rounds = mode;
            fe.ava.session.list.dirty = true;
        }
    }

    /// The round's banner over the chat layer (empty: none); a server's text in it (a rider's name) is shown as names
    /// are (`fe::ava::shown`).
    pub fn session_banner(&mut self, text: &str) {
        let Some(fe) = self.fe.as_mut() else { return };
        if fe.ava.session.active && fe.ava.session.banner != text {
            fe.ava.session.banner = text.to_string();
        }
    }

    // PORT(choice): a spectator's lines: the watched rider's card at the picture's bottom left, and under it a
    // bar as wide as the controls of the camera in use, with the disc's button pictures for a pad and drawn key caps
    // for the keyboard, which the disc has none of (also outside a server's session: a Global Event's watcher has no
    // session); `banner`, when given, replaces the session's banner. The retail game has no spectator.
    pub fn spectate_lines(&mut self, banner: Option<&str>, viewing: Viewing, guide: Option<Guide>) {
        let Some(fe) = self.fe.as_mut() else { return };
        let s = &mut fe.ava.session;
        if let Some(text) = banner
            && s.banner != text
        {
            s.banner = text.to_string();
        }
        if s.viewing != viewing {
            s.viewing = viewing;
        }
        s.guide = guide;
        if guide.is_none() {
            s.standings = None;
        }
    }
}
