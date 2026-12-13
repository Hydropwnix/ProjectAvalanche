use std::collections::BTreeSet;

use super::{CONFIRM, MAX_MESSAGES, Mods};
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::loc::Localization;

// PORT(choice): at most 64 offers held (each mounted package names at most 8 it replaces; a player has a few), a title
// shown with at most 40 characters, at most 3 of what stays named (then their count), the popup's text at most 600
// characters; the console has no mods.
pub const MAX_OFFERS: usize = 64;
const TITLE: usize = 40;
const LEFT_SHOWN: usize = 3;
const BODY: usize = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moves {
    pub stored: usize,
    pub profile_stored: usize,
    pub entries: usize,
    pub files: usize,
}

impl Moves {
    pub fn is_empty(&self) -> bool {
        *self == Moves::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub new: Named,
    pub olds: Vec<Named>,
    pub moves: Moves,
    pub left: Vec<String>,
    pub refused: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub new: String,
    pub olds: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Successions {
    offers: Vec<Offer>,
    asked: BTreeSet<String>,
    pub(super) asking: Option<String>,
    answers: Vec<Answer>,
}

impl Successions {
    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    pub fn any(&self) -> bool {
        !self.offers.is_empty()
    }
}

fn named(n: &Named) -> String {
    if n.title.is_empty() || n.title == n.name {
        return n.name.clone();
    }
    format!("{} ({})", crate::game::fe::ava::cut(&n.title, TITLE), n.name)
}

fn body(o: &Offer, loc: &mut Localization) -> String {
    let new = named(&o.new);
    let olds = o.olds.iter().map(named).collect::<Vec<_>>().join(", ");
    if let Some(why) = &o.refused {
        return loc.format("TXT_AVA_MODS_SUCCESSION_REFUSED", &[&new, &olds, why]);
    }
    let m = o.moves;
    let mut what = if m.is_empty() {
        loc.format("TXT_AVA_MODS_SUCCESSION_NOTHING", &[])
    } else {
        let n = |v: usize| v.to_string();
        let (a, b, c, d) = (n(m.stored), n(m.profile_stored), n(m.entries), n(m.files));
        loc.format("TXT_AVA_MODS_SUCCESSION_MOVES", &[&a, &b, &c, &d])
    };
    if !o.left.is_empty() {
        let mut shown: Vec<String> = o.left.iter().take(LEFT_SHOWN).cloned().collect();
        if o.left.len() > LEFT_SHOWN {
            shown.push(loc.format("TXT_AVA_MODS_SUCCESSION_MORE", &[&(o.left.len() - LEFT_SHOWN).to_string()]));
        }
        what.push(' ');
        what.push_str(&loc.format("TXT_AVA_MODS_SUCCESSION_LEFT", &[&shown.join(", ")]));
    }
    loc.format("TXT_AVA_MODS_SUCCESSION", &[&new, &olds, &what])
}

pub fn set_offers(m: &mut Mods, mut offers: Vec<Offer>) {
    let mut seen = BTreeSet::new();
    offers.retain(|o| seen.insert(o.new.name.clone()));
    offers.truncate(MAX_OFFERS);
    let s = &mut m.successions;
    if s.asking.as_ref().is_some_and(|a| !offers.iter().any(|o| &o.new.name == a)) {
        s.asking = None;
    }
    s.offers = offers;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Raise {
    Ask(Offer),
    Tell(Offer),
}

pub(super) fn next(m: &mut Mods, nav_idle: bool, popups: usize) -> Option<Raise> {
    let free = m.active
        && nav_idle
        && popups == 0
        && matches!(m.place(), super::Place::Packages)
        && !m.message_up
        && m.messages.is_empty()
        && m.confirm.is_none()
        && m.entry.is_none()
        && m.successions.asking.is_none();
    if !free {
        return None;
    }
    let s = &mut m.successions;
    let offer = s.offers.iter().find(|o| !s.asked.contains(&o.new.name)).cloned()?;
    s.asked.insert(offer.new.name.clone());
    if offer.refused.is_some() {
        return Some(Raise::Tell(offer));
    }
    s.asking = Some(offer.new.name.clone());
    Some(Raise::Ask(offer))
}

pub(super) fn answer(m: &mut Mods, yes: bool) -> Option<Option<(String, Vec<String>)>> {
    let new = m.successions.asking.take()?;
    let s = &mut m.successions;
    let Some(offer) = s.offers.iter().find(|o| o.new.name == new) else { return Some(None) };
    let olds: Vec<String> = offer.olds.iter().map(|o| o.name.clone()).collect();
    if yes {
        s.answers.push(Answer { new: new.clone(), olds: olds.clone() });
        s.offers.retain(|o| o.new.name != new);
    }
    Some(Some((new, olds)))
}

pub(super) fn raise(fe: &mut FrontEnd, env: &mut FeEnv, popups: usize) {
    let Some(r) = next(&mut fe.ava.mods, env.nav_idle, popups) else { return };
    let offer = match &r {
        Raise::Ask(o) | Raise::Tell(o) => o,
    };
    let glyphs = fe.ava.glyphs.clone();
    let text = crate::game::fe::ava::bounded(&body(offer, env.loc), BODY, glyphs.as_ref());
    let olds: Vec<&str> = offer.olds.iter().map(|o| o.name.as_str()).collect();
    let (new, olds, m) = (&offer.new.name, olds.join(", "), offer.moves);
    match &r {
        Raise::Tell(_) => {
            let why = offer.refused.as_deref().unwrap_or_default();
            fe.note(format!("mods: {new} replaces {olds}: refused, told ({why})"));
            message(&mut fe.ava.mods, text);
        }
        Raise::Ask(_) => {
            env.values.set_str(crate::game::fe::popup::POPUP_BODY, text);
            env.nav_events.push(CONFIRM.into());
            let (a, b, c, d, left) = (m.stored, m.profile_stored, m.entries, m.files, offer.left.len());
            let what = format!("{a} stored, {b} of the profile's, {c} entries, {d} files; {left} stay");
            fe.note(format!("mods: asked whether {new} takes over {olds} ({what})"));
        }
    }
}

pub(super) fn answered(fe: &mut FrontEnd, yes: bool) -> bool {
    let Some(got) = answer(&mut fe.ava.mods, yes) else { return false };
    if let Some((new, olds)) = got {
        let word = if yes { "yes" } else { "no: nothing moves" };
        fe.note(format!("mods: {new} takes over {}: {word}", olds.join(", ")));
    }
    true
}

fn message(m: &mut Mods, text: String) {
    if m.messages.len() < MAX_MESSAGES {
        m.messages.push_back(text);
    }
}

impl crate::game::GameUi {
    pub fn set_mod_successions(&mut self, offers: Vec<Offer>) {
        self.fe_call(|fe, _| {
            fe.note(format!("mods: {} package successions to ask", offers.len()));
            set_offers(&mut fe.ava.mods, offers);
        });
    }

    pub fn take_mod_succession_answers(&mut self) -> Vec<Answer> {
        self.fe.as_mut().map(|f| std::mem::take(&mut f.ava.mods.successions.answers)).unwrap_or_default()
    }

    pub fn mod_succession_done(&mut self, answer: &Answer, done: Result<(), String>) {
        self.fe_call(|fe, env| {
            let olds = answer.olds.join(", ");
            let text = match &done {
                Ok(()) => {
                    fe.note(format!("mods: {} takes over {olds} at the next start", answer.new));
                    env.loc.format("TXT_AVA_MODS_SUCCESSION_DONE", &[&answer.new, &olds])
                }
                Err(why) => {
                    fe.note(format!("mods: {} does not take over {olds}: {why}", answer.new));
                    env.loc.format("TXT_AVA_MODS_SUCCESSION_FAILED", &[why])
                }
            };
            let glyphs = fe.ava.glyphs.clone();
            message(&mut fe.ava.mods, crate::game::fe::ava::bounded(&text, BODY, glyphs.as_ref()));
        });
    }
}

#[cfg(test)]
mod tests;
