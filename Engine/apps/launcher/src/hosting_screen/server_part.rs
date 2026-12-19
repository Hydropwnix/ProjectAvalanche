use eframe::egui;

use crate::app::Launcher;
use crate::updater::words::{self, Told};
use crate::updater::{Ended, Goal, Kind, Work};

pub const PART: &str = "server";

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    News,
    Looking,
    Begun,
    Failed(Told),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Get {
    Not(String),
    Waiting,
    Offer(Option<u64>),
    Checking,
    Getting { fraction: f32, received: u64, total: u64 },
    Ready(&'static str),
    Installing,
    Paused,
    Failed(Told),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub none: Option<String>,
    pub looked: bool,
    pub lacks: Option<u64>,
    pub looking: bool,
    pub getting: Option<(f32, u64, u64)>,
    pub installing: bool,
    pub ready: bool,
    pub waits: Option<&'static str>,
    pub asking: bool,
    pub paused: bool,
}

impl Get {
    pub fn of(seen: &Seen, asked: Option<&Asked>) -> Get {
        if let Some(why) = &seen.none {
            return Get::Not(why.clone());
        }
        match asked {
            Some(Asked::Failed(told)) => return Get::Failed(told.clone()),
            Some(Asked::News | Asked::Looking) => return Get::Checking,
            Some(Asked::Begun) => {
                if let Some((fraction, received, total)) = seen.getting {
                    return Get::Getting { fraction, received, total };
                }
                match (seen.installing, seen.ready, seen.waits) {
                    (true, ..) | (false, true, None) => return Get::Installing,
                    (false, true, Some(why)) => return Get::Ready(why),
                    _ => {}
                }
                if seen.paused {
                    return Get::Paused;
                }
                if seen.asking || seen.looking {
                    return Get::Checking;
                }
            }
            None => {}
        }
        if !seen.looked || seen.looking {
            return Get::Waiting;
        }
        Get::Offer(seen.lacks)
    }
}

impl Launcher {
    pub(super) fn server_seen(&self) -> Seen {
        let Some(u) = &self.updates else {
            return Seen { none: Some("this launcher has no updater".into()), ..Seen::default() };
        };
        if let Some(why) = u.none() {
            return Seen { none: Some(why.to_owned()), ..Seen::default() };
        }
        let lacks = u.looked.as_ref().and_then(|l| l.parts.iter().find(|p| p.id == PART && !p.wanted));
        let getting = match (&u.work, u.reached()) {
            (Work::Preparing { .. }, Some(r)) => Some((r.fraction, r.received.min(r.download), r.download)),
            _ => None,
        };
        Seen {
            none: None,
            looked: u.looked.is_some(),
            lacks: lacks.map(|p| p.bytes),
            looking: matches!(u.work, Work::Looking { .. }),
            getting,
            installing: matches!(u.work, Work::Installing(_)),
            ready: u.ready.is_some(),
            waits: self.restart_blocker(),
            asking: u.confirm.is_some(),
            paused: u.ended == Some(Ended::Paused),
        }
    }

    pub(super) fn download_server(&mut self, ctx: &egui::Context) {
        let Some(u) = &mut self.updates else { return };
        if !matches!(u.work, Work::Rest) {
            return;
        }
        u.ended = None;
        u.told = None;
        self.flow.ask_again();
        if !u.looked.as_ref().is_some_and(|l| !l.here.known.is_empty()) {
            u.look(ctx, Goal::News(None));
            self.host.server_asked = matches!(u.work, Work::Looking { .. }).then_some(Asked::News);
            return;
        }
        let lacks = u.looked.as_ref().is_some_and(|l| l.parts.iter().any(|p| p.id == PART && !p.wanted));
        let goal = if lacks {
            let mut parts = u.parts.clone();
            parts.insert(PART.to_owned(), true);
            Goal::Parts(parts)
        } else {
            Goal::Repair
        };
        u.look(ctx, goal);
        self.host.server_asked = matches!(u.work, Work::Looking { .. }).then_some(Asked::Looking);
    }

    pub fn server_part_flow(&mut self, ctx: &egui::Context) {
        let Some(asked) = self.host.server_asked.clone() else { return };
        let Some(u) = &self.updates else {
            self.host.server_asked = None;
            return;
        };
        let rest = matches!(u.work, Work::Rest);
        if rest && crate::command::server_exe().is_file() {
            self.host.server_asked = None;
            return;
        }
        match asked {
            Asked::News if rest => {
                let looked = u.looked.as_ref();
                match (&u.told, looked.filter(|l| !l.here.known.is_empty())) {
                    (Some(told), _) if !told.good => self.host.server_asked = Some(Asked::Failed(told.clone())),
                    (_, Some(_)) => self.download_server(ctx),
                    _ => {
                        let problem = looked.and_then(|l| l.problem.as_ref()).map(words::of);
                        self.host.server_asked = Some(Asked::Failed(problem.unwrap_or_else(no_news)));
                    }
                }
            }
            Asked::Looking if rest => {
                let step = u.looked.as_ref().and_then(|l| l.step.clone());
                match (&u.told, step) {
                    (Some(told), _) if !told.good => self.host.server_asked = Some(Asked::Failed(told.clone())),
                    (_, Some(step)) if matches!(step.kind, Kind::Parts | Kind::Repair) => {
                        self.host.server_asked = Some(Asked::Begun);
                        self.begin_update(ctx);
                    }
                    _ => self.host.server_asked = Some(Asked::Failed(nothing_found())),
                }
            }
            Asked::Begun if rest => match &u.ended {
                Some(Ended::Failed(told)) => self.host.server_asked = Some(Asked::Failed(told.clone())),
                Some(Ended::Paused) => {}
                None if u.confirm.is_none() && u.ready.is_none() => self.host.server_asked = None,
                None => {}
            },
            _ => {}
        }
    }
}

fn nothing_found() -> Told {
    Told { good: false, text: "This version's files have no dedicated server for this system.".into(), detail: None }
}

fn no_news() -> Told {
    let text =
        "No signed news of this version could be accepted, so there is nowhere to download from. Try again later.";
    Told { good: false, text: text.into(), detail: None }
}

pub fn getting_line(received: u64, total: u64, fraction: f32) -> String {
    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
    format!("Downloading the dedicated server: {} of {} ({percent} %).", words::size(received), words::size(total))
}

#[cfg(test)]
mod tests;
