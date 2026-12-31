use crate::game::fe::pause::POPUP_IS_ACTIVE;
use crate::game::fe::{FeEnv, FrontEnd};

pub const PROVIDER: &str = "avaspectatepause";
pub const PAUSE_ACTION: &str = "A_AvaPauseSpectate";
pub const CONFIRM: &str = "ava_spectate_confirm";
pub const CONFIRM_YES: &str = "do_ava_spectate_yes";
pub const MESSAGE: &str = "ava_spectate_message";

/// What the player is in the ride under way, as the pause menu offers the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    /// Nothing to choose: no ride with others, or a round under way that the player came too late for.
    #[default]
    None,
    /// A rider; `run`: a run counts now, which watching gives up.
    Rider { run: bool },
    /// A watcher by choice; `next`: a round is under way, so it rides from the next one on.
    Watcher { next: bool },
}

/// What riding costs a watcher.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Entry {
    #[default]
    Free,
    Fee(i32),
    TooPoor(i32),
}

#[derive(Debug, Default)]
pub struct Spectate {
    /// The level is a Global Event's that the player watches: it has no ride to start over.
    pub watching: bool,
    part: Part,
    entry: Entry,
    wish: Option<bool>,
}

impl Spectate {
    pub fn part(&self) -> Part {
        self.part
    }

    /// The player's choice from the pause menu: to watch, or to ride.
    pub fn take_wish(&mut self) -> Option<bool> {
        self.wish.take()
    }
}

/// Every frame of a ride with others: what the player is.
pub fn offer(fe: &mut FrontEnd, part: Part, entry: Entry) {
    let s = &mut fe.ava.spectate;
    if (s.part, s.entry) != (part, entry) {
        (s.part, s.entry) = (part, entry);
        if fe.pause.active {
            fe.publish.push("dp_pause_menu_data".into());
        }
    }
}

// PORT(choice): in a ride with others the pause menu has Spectate for a rider, and Ride, or Ride Next Round while a
// round is under way, for a player who chose to watch; one who came after a round's start watches it to its end and is
// offered nothing. Giving a run up, and an entry fee, are asked about first. The original has no spectator.
pub fn item(fe: &FrontEnd) -> Option<&'static str> {
    match fe.ava.spectate.part {
        Part::None => None,
        Part::Rider { .. } => Some("TXT_AVA_PAUSE_SPECTATE"),
        Part::Watcher { next: false } => Some("TXT_AVA_PAUSE_RIDE"),
        Part::Watcher { next: true } => Some("TXT_AVA_PAUSE_RIDE_NEXT"),
    }
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    if action != PAUSE_ACTION || !fe.pause.active {
        return;
    }
    fe.pause.last = Some(PAUSE_ACTION);
    let (popup, body) = match (fe.ava.spectate.part, fe.ava.spectate.entry) {
        (Part::None, _) => return,
        (Part::Rider { run: true }, _) => (CONFIRM, env.loc.text("TXT_AVA_SPECTATE_GIVE_UP")),
        (Part::Watcher { .. }, Entry::Fee(fee)) => {
            let fee = env.loc.currency32(fee, false);
            (CONFIRM, env.loc.format("TXT_AVA_SPECTATE_FEE", &[&fee]))
        }
        (Part::Watcher { .. }, Entry::TooPoor(fee)) => {
            let fee = env.loc.currency32(fee, false);
            (MESSAGE, env.loc.format("TXT_AVA_SPECTATE_TOO_POOR", &[&fee]))
        }
        _ => return choose(fe, env),
    };
    env.values.set_bool(POPUP_IS_ACTIVE, true);
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, body);
    env.nav_events.push(popup.into());
}

/// The other part chosen (at once, or by the question's Yes): the menu closes as by Resume.
pub fn choose(fe: &mut FrontEnd, env: &mut FeEnv) {
    let watch = match fe.ava.spectate.part {
        Part::Rider { .. } => Some(true),
        Part::Watcher { .. } => Some(false),
        // (the round began or ended while the question stood)
        Part::None => None,
    };
    if let Some(watch) = watch {
        fe.note(format!("pause menu: the player chooses to {}", if watch { "watch" } else { "ride" }));
        fe.ava.spectate.wish = Some(watch);
    }
    crate::game::fe::pause::action(fe, env, "A_GameResume");
}

/// A line to the player in the ride (the chat's notices).
pub fn say(fe: &mut FrontEnd, text: String) {
    fe.note(format!("spectate: {text}"));
    #[cfg(feature = "net")]
    {
        let now = fe.time;
        fe.ava.session.chat.notice(text, now);
    }
}
