use crate::game::fe::pause::POPUP_IS_ACTIVE;
use crate::game::fe::{FeEnv, FrontEnd};

pub const PROVIDER: &str = "avaspectatepause";
pub const PAUSE_ACTION: &str = "A_AvaPauseSpectate";
pub const CONFIRM: &str = "ava_spectate_confirm";
pub const CONFIRM_YES: &str = "do_ava_spectate_yes";
pub const MESSAGE: &str = "ava_spectate_message";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    Rider {
        run: bool,
    },
    Watcher {
        next: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Entry {
    #[default]
    Free,
    Fee(i32),
    TooPoor(i32),
}

#[derive(Debug, Default)]
pub struct Spectate {
    pub watching: bool,
    part: Part,
    entry: Entry,
    wish: Option<bool>,
}

impl Spectate {
    pub fn part(&self) -> Part {
        self.part
    }

    pub fn take_wish(&mut self) -> Option<bool> {
        self.wish.take()
    }
}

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
            (CONFIRM, env.loc.format("TXT_AVA_SPECTATE_FEE", &[&fee.to_string()]))
        }
        (Part::Watcher { .. }, Entry::TooPoor(fee)) => {
            (MESSAGE, env.loc.format("TXT_AVA_SPECTATE_TOO_POOR", &[&fee.to_string()]))
        }
        _ => return choose(fe, env),
    };
    env.values.set_bool(POPUP_IS_ACTIVE, true);
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, body);
    env.nav_events.push(popup.into());
}

pub fn choose(fe: &mut FrontEnd, env: &mut FeEnv) {
    let watch = match fe.ava.spectate.part {
        Part::Rider { .. } => Some(true),
        Part::Watcher { .. } => Some(false),
        Part::None => None,
    };
    if let Some(watch) = watch {
        fe.note(format!("pause menu: the player chooses to {}", if watch { "watch" } else { "ride" }));
        fe.ava.spectate.wish = Some(watch);
    }
    crate::game::fe::pause::action(fe, env, "A_GameResume");
}

pub fn say(fe: &mut FrontEnd, text: String) {
    fe.note(format!("spectate: {text}"));
    #[cfg(feature = "net")]
    {
        let now = fe.time;
        fe.ava.session.chat.notice(text, now);
    }
}
