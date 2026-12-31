//! A network session's screens inside its level (port feature, phase F2's in-level part: `multiplayer.md` §10.9):
//! the pause menu's items of a session ([`pause`]: Resume, Players, Settings, Leave server), the Players screen
//! ([`players`]), the chat layer over the HUD with its entry on the keyboard and the pad's quick chat ([`chat`]). The
//! host — the game's network session — tells them the session, its players and the chat's lines, and takes the
//! player's lines; nothing here talks to the network. Every text a server or a player sent is shown as the names are
//! (`super::shown`: the fonts' characters, `<`, `>`, `&` as `?`), in plain text fields, never as HTML.
// Docs/research/ui.md §27

pub mod chat;
pub mod pause;
pub mod players;
pub mod results;
pub mod standings;
pub mod viewing;

use std::collections::BTreeSet;

pub use ssx_net_proto::PlayerStatus;

use crate::game::event_riders::roster::Roster;

/// A player of the session as the host tells it (the replicated players of this client's instance, itself included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionPlayer {
    pub rider: u16,
    pub name: String,
    /// The first 8 bytes of its player id: the mute's key.
    pub key_id: [u8; 8],
    /// Its look's `character` key, once it sent one (none while it is away from the level).
    pub character: Option<u32>,
    pub status: Option<PlayerStatus>,
    /// The server's measure of its link's round trip.
    pub ping_ms: Option<u16>,
    /// This client's own player.
    pub own: bool,
    /// Its place (1-based) and row in the round's standings (phase 3), once it has one.
    pub place: Option<u16>,
    pub standing: Option<ssx_net_proto::StandingRow>,
}

/// Who sent a chat line, as the host resolved its rider number on the roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sender {
    Player {
        name: String,
        key_id: [u8; 8],
    },
    /// The server's own line (the operator's `say`).
    Server,
}

/// What a received line says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Text(String),
    /// A quick-chat line by its index (shown in this client's language).
    Quick(u8),
}

/// What the host hands the chat each frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatIn {
    Line {
        from: Sender,
        body: Body,
    },
    /// The server dropped this client's line over its rate; the next is taken after `wait_ms`.
    Flood {
        wait_ms: u16,
    },
    /// The server's chat is off.
    Disabled,
    // resources (net6)
    /// The server's client-mod policy switched the player's own client mods off for the session (`modding.md` §5.3:
    /// "the game says which"): their simulation parts (`presentation`) or the whole mods (`none`, `whole`), by name.
    ModsOff {
        names: Vec<String>,
        whole: bool,
    },
    // operation (net4b)
    /// The server's operator muted this player (protocol 10): until when (`2026-11-07 18:35 UTC`; `None`: no end), and
    /// the operator's reason (may be empty).
    Muted {
        until: Option<String>,
        reason: String,
    },
}

/// A line the player sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatOut {
    Text(String),
    Quick(u8),
}

/// The session's state on the front end's side.
#[derive(Default)]
pub struct Session {
    /// A session's level may be up (from the host's begin to its end).
    pub active: bool,
    /// The chat is RiderNet's (`crate::game::ridernet_chat`: a Global Event's or a heat's room), no session's.
    pub ridernet: bool,
    /// That room is a head-to-head heat's.
    pub heat: bool,
    /// The server's name (its `/info`), for the Leave popup and the Players screen.
    pub server: String,
    pub max_players: Option<u16>,
    pub players: Vec<SessionPlayer>,
    /// What the chat has told of who comes and who goes ([`Session::tell_riders`]), and the front end's time from which
    /// it looks again.
    pub roster: Roster,
    pub roster_from: f64,
    /// The players muted by this player (their key ids), for this session only: their lines are not shown.
    pub muted: BTreeSet<[u8; 8]>,
    pub chat: chat::Chat,
    pub quick: chat::Quick,
    pub list: players::Players,
    /// The session's instance runs rounds (race, trick, survive; phase 3): its mode — the Players screen shows the
    /// places and the values, the results stay up until the server's next round; none in freeride.
    pub rounds: Option<ssx_net_proto::Mode>,
    /// The round's banner over the chat layer (the host's text: the lobby's wait, the countdown, the rider watched; the
    /// fonts' characters only).
    pub banner: String,
    /// A spectator's: the watched rider's card, and the controls in the bar under it.
    pub viewing: viewing::Viewing,
    pub guide: Option<viewing::Guide>,
    /// The spectator's list, while it is open.
    pub standings: Option<standings::Standings>,
    /// The round's results being left for the next round: the way (the post-race menu's restart or quit) and the front
    /// end's time it was asked (`results::ResultsExit`).
    pub results_exit: Option<(results::ResultsExit, f64)>,
    /// The post-race menu's quit chosen for the next round's drop (the front end's time): the level is being left.
    pub results_quit: Option<f64>,
    /// The notice the session's last launch left for its level (the console's low-survival warning,
    /// `equipment::session_low_survival`): said on the chat layer when it comes with the level
    /// ([`chat::level_shown`]), once.
    pub launch_notice: Option<String>,
}

impl Session {
    /// A session begins: nothing of the last one is kept (its mutes included).
    pub fn begin(&mut self, server: &str, max_players: Option<u16>) {
        *self = Session { active: true, server: server.to_string(), max_players, ..Session::default() };
        self.chat.channels.offer(&[chat::channels::Channel::Server]);
    }

    /// The chat of the ride the player is in: a session's server, or RiderNet's room of its event or heat.
    pub fn own_channel(&self) -> Option<chat::channels::Channel> {
        use chat::channels::Channel;
        match (self.active, self.ridernet, self.heat) {
            (true, ..) => Some(Channel::Server),
            (false, true, true) => Some(Channel::Heat),
            (false, true, false) => Some(Channel::Event),
            (false, false, _) => None,
        }
    }

    /// The chat layer has a chat of the ride's: a session's or a RiderNet room's (`chat::chats` has all).
    pub fn chats(&self) -> bool {
        self.active || self.ridernet
    }

    /// The start is waited for (the host's word; a session's lobby or countdown, or a rider watched: the banner's
    /// times).
    pub fn waits(&self) -> bool {
        self.chat.waiting || !self.banner.is_empty()
    }

    /// A pad may type on the on-screen keyboard: before the start, on the pause and after the finish.
    // PORT(choice): in a ride under way a pad has the quick chat's lines alone, the on-screen keyboard would cover the
    // ride and take both hands. The console had no text chat.
    pub fn pad_types(&self) -> bool {
        self.waits() || self.chat.beside || self.chat.menu
    }

    /// RiderNet's room of an event is left: its lines and its mutes are not the next one's.
    pub fn leave_room(&mut self) {
        self.muted.clear();
        self.chat.lines.clear();
        self.chat.dirty = true;
    }

    /// The session ended.
    pub fn end(&mut self) {
        *self = Session::default();
    }

    /// The players as the host tells them; the Players screen is made again when they changed.
    pub fn set_players(&mut self, mut players: Vec<SessionPlayer>) {
        // the order the screen shows: a round's places first (the standings' order), then by name and rider number
        players.sort_by(|a, b| {
            let place = |p: &SessionPlayer| p.place.map_or(u32::MAX, u32::from);
            place(a).cmp(&place(b)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())).then(a.rider.cmp(&b.rider))
        });
        if players != self.players {
            self.players = players;
            self.list.dirty = true;
        }
    }

    /// Who came and who went on the session's server, as the chat's lines at `now`, looked at twice a second: from the
    /// time its level is up and this client's player is on the roster; `shown`: a name as the chat shows it.
    pub fn tell_riders(&mut self, now: f64, shown: impl Fn(&str) -> String) {
        if now < self.roster_from || !self.chat.up || !self.players.iter().any(|p| p.own) {
            return;
        }
        self.roster_from = now + 0.5;
        let others: Vec<_> = self.players.iter().filter(|p| !p.own).map(|p| (p.key_id, shown(&p.name))).collect();
        for said in self.roster.step(now, &others) {
            self.chat.riders(chat::channels::Channel::Server, said, now);
        }
    }

    pub fn muted(&self, key_id: &[u8; 8]) -> bool {
        self.muted.contains(key_id)
    }

    /// Mutes or unmutes a player (never this client's own); the chat is made again.
    pub fn toggle_mute(&mut self, key_id: [u8; 8]) -> bool {
        if self.players.iter().any(|p| p.own && p.key_id == key_id) {
            return false;
        }
        if !self.muted.remove(&key_id) {
            self.muted.insert(key_id);
        }
        self.chat.dirty = true;
        self.list.dirty = true;
        true
    }
}
