use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use bevy::prelude::*;

pub const HUB: &str = "AvaHub";
pub const NOTICE_EVENT: &str = "ava_mods_notice";
pub const NOTICE_OK: &str = "ava_mods_notice_ok";
pub const NOTICE_POPUP: &str = "ava_mods_notice";
pub const NOTICE_CLOSE: &str = "ava_mods_notice_close";
const OPEN_FRAMES: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ours {
    Absent,
    Under,
    Top,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Due {
    pub package: String,
    pub text: String,
    pub key: String,
}

#[derive(Debug, PartialEq)]
pub(super) enum Act {
    None,
    Raise(Due),
    Record(Due),
    GiveUp,
    Close(Due),
}

#[derive(Default)]
enum Step {
    #[default]
    Idle,
    Raised {
        due: Due,
        depth: usize,
        frames: u32,
    },
    Showing {
        due: Due,
        depth: usize,
    },
    Closing {
        due: Due,
        frames: u32,
    },
    Off,
}

#[derive(Default)]
pub(super) struct Notices {
    due: VecDeque<Due>,
    step: Step,
}

impl Notices {
    pub(super) fn new(packages: Vec<Due>, told: &BTreeMap<String, String>) -> Self {
        let due = packages.into_iter().filter(|d| told.get(&d.package) != Some(&d.key)).collect();
        Notices { due, step: Step::Idle }
    }

    pub(super) fn step(&mut self, menu: bool, depth: usize) -> Act {
        match std::mem::take(&mut self.step) {
            Step::Idle if menu && depth == 0 => match self.due.pop_front() {
                Some(due) => {
                    self.step = Step::Raised { due: due.clone(), depth, frames: 0 };
                    Act::Raise(due)
                }
                None => Act::None,
            },
            Step::Raised { due, depth: d, .. } if depth > d => {
                self.step = Step::Showing { due, depth: d };
                Act::None
            }
            Step::Raised { due, depth: d, frames } if frames < OPEN_FRAMES => {
                self.step = Step::Raised { due, depth: d, frames: frames + 1 };
                Act::None
            }
            Step::Raised { .. } => {
                self.step = Step::Off;
                Act::GiveUp
            }
            Step::Showing { due, depth: d } if depth <= d => Act::Record(due),
            other => {
                self.step = other;
                Act::None
            }
        }
    }

    pub(super) fn closing(&self) -> bool {
        matches!(self.step, Step::Closing { .. })
    }

    pub(super) fn left(&mut self, ours: Ours, idle: bool) -> Act {
        match (std::mem::take(&mut self.step), ours) {
            (Step::Raised { due, .. } | Step::Showing { due, .. } | Step::Closing { due, .. }, Ours::Absent)
                if idle =>
            {
                self.due.push_front(due);
                Act::None
            }
            (Step::Raised { due, .. } | Step::Showing { due, .. }, Ours::Top) if idle => {
                self.step = Step::Closing { due: due.clone(), frames: 0 };
                Act::Close(due)
            }
            (Step::Closing { due, frames }, Ours::Top) if idle && frames >= OPEN_FRAMES => {
                self.step = Step::Closing { due: due.clone(), frames: 0 };
                Act::Close(due)
            }
            (Step::Closing { due, frames }, _) => {
                self.step = Step::Closing { due, frames: frames.saturating_add(1) };
                Act::None
            }
            (other, _) => {
                self.step = other;
                Act::None
            }
        }
    }
}

#[derive(Resource, Default)]
pub(super) struct ModNotices {
    reading: Option<Mutex<Receiver<Vec<Due>>>>,
    read: Option<Vec<Due>>,
    notices: Option<Notices>,
}

impl ModNotices {
    pub(super) fn start(roots: Vec<PathBuf>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("mod-notices".into()).spawn(move || {
            let _ = tx.send(roots.iter().filter_map(|r| due_of(r)).collect());
        });
        match spawned {
            Ok(_) => ModNotices { reading: Some(Mutex::new(rx)), ..Default::default() },
            Err(e) => {
                warn!("scripts: the mods' notices: no thread to read the packages ({e})");
                ModNotices::default()
            }
        }
    }
}

fn due_of(root: &std::path::Path) -> Option<Due> {
    let m = ssx_content::package::PackageSource::open(root).ok()?.manifest;
    let (told, key) = (m.told()?, m.told_key()?);
    let r = &m.resource;
    let title = if r.title.is_empty() { &r.name } else { &r.title };
    let title = ssx_core::text::shown_max(title, 64);
    Some(Due { package: r.name.clone(), text: format!("{title} is active. {told}"), key })
}

pub(super) fn show(mut n: ResMut<ModNotices>, mut ui: ResMut<ssx_bevy::shell::game_mode::GameUiRes>) {
    let n = &mut *n;
    if n.read.is_none()
        && let Some(rx) = &n.reading
    {
        let got = match rx.lock().map(|r| r.try_recv()) {
            Ok(Ok(read)) => Some(read),
            Ok(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            _ => None,
        };
        (n.read, n.reading) = (got, None);
    }
    let ui = &mut ui.0;
    let Some(fe) = ui.fe.as_ref() else { return };
    let file = fe.ava.options.file.clone();
    if n.notices.is_none() {
        let Some(read) = n.read.take() else { return };
        let told = match file.as_deref().map(ssx_assets::mods_told::read) {
            Some(Ok(told)) => told,
            Some(Err(e)) => {
                warn!("scripts: the mods' notices: {} unread ({e}): every package is told again", "mods_told");
                BTreeMap::new()
            }
            None => BTreeMap::new(),
        };
        n.notices = Some(Notices::new(read, &told));
    }
    let Some(notices) = n.notices.as_mut() else { return };
    let (hub, idle) = (ui.nav.is_active(HUB), ui.nav.idle());
    let menu = hub && idle && !ui.views_loading() && !ui.text_focused();
    let stack = &fe.popups.stack;
    let ours = match stack.iter().rposition(|p| p == NOTICE_POPUP) {
        None => Ours::Absent,
        Some(i) if i + 1 == stack.len() => Ours::Top,
        Some(_) => Ours::Under,
    };
    let act = match hub && !notices.closing() {
        true => notices.step(menu, stack.len()),
        false => notices.left(ours, idle),
    };
    match act {
        Act::None => {}
        Act::Raise(due) => {
            let glyphs = fe.ava.glyphs.clone();
            let body = ssx_ui::game::fe::ava::shown(&due.text, glyphs.as_ref());
            ui.values.set_str(ssx_ui::game::fe::popup::POPUP_BODY, body);
            ui.nav.raise(NOTICE_EVENT);
            info!("scripts: [{}] the player is told what it can do ({})", due.package, due.key);
        }
        Act::Record(due) => {
            let Some(path) = file else {
                info!("scripts: [{}] told; no settings file to remember it in", due.package);
                return;
            };
            let spawned =
                std::thread::Builder::new().name("mods-told".into()).spawn(
                    move || match ssx_assets::mods_told::record(&path, &due.package, &due.key) {
                        Ok(()) => info!("scripts: [{}] remembered as told ({})", due.package, due.key),
                        Err(e) => warn!("scripts: [{}] not remembered as told: {e}", due.package),
                    },
                );
            if let Err(e) = spawned {
                warn!("scripts: the mods' notices: no thread to remember a notice ({e})");
            }
        }
        Act::Close(due) => {
            ui.nav.raise(NOTICE_CLOSE);
            info!("scripts: [{}] the menu was left with its notice up: closed, told again on the menu", due.package);
        }
        Act::GiveUp => {
            warn!("scripts: the mods' notice did not open (no popup for {NOTICE_EVENT} on {HUB}); not told")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due(package: &str, key: &str) -> Due {
        Due { package: package.into(), text: format!("{package} is active."), key: key.into() }
    }

    fn next_raise(n: &mut Notices) -> Option<Due> {
        (0..100).find_map(|_| match n.step(true, 0) {
            Act::Raise(d) => Some(d),
            _ => None,
        })
    }

    #[test]
    fn each_package_and_declaration_set_is_told_once() {
        let told =
            BTreeMap::from([("same".to_string(), "api2:none".to_string()), ("changed".into(), "api1:none".into())]);
        let packages = vec![due("same", "api2:none"), due("changed", "api2:career"), due("new", "api2:none")];
        let mut n = Notices::new(packages, &told);
        assert_eq!(n.step(false, 0), Act::None);
        assert_eq!(n.step(true, 1), Act::None);
        let first = next_raise(&mut n).expect("told");
        assert_eq!(first, due("changed", "api2:career"));
        assert_eq!(n.step(true, 1), Act::None);
        assert_eq!(n.step(false, 1), Act::None);
        assert_eq!(n.step(true, 0), Act::Record(first));
        let second = next_raise(&mut n).expect("told");
        assert_eq!(second, due("new", "api2:none"));
        assert_eq!(n.step(true, 1), Act::None);
        assert_eq!(n.step(true, 0), Act::Record(second));
        assert_eq!(next_raise(&mut n), None);
    }

    #[test]
    fn a_notice_is_raised_only_while_no_popup_is_up() {
        let mut n = Notices::new(vec![due("a", "api2:none"), due("b", "api2:none")], &BTreeMap::new());
        for depth in [1, 2, 1] {
            for _ in 0..200 {
                assert_eq!(n.step(true, depth), Act::None);
            }
        }
        let a = next_raise(&mut n).expect("raised once the stack is empty");
        assert_eq!(a.package, "a");
        assert_eq!(n.step(true, 1), Act::None);
        assert_eq!(n.step(true, 2), Act::None);
        assert_eq!(n.step(true, 1), Act::None);
        assert_eq!(n.step(true, 0), Act::Record(a));
        assert_eq!(n.step(true, 1), Act::None);
        assert_eq!(next_raise(&mut n).map(|d| d.package), Some("b".into()));
    }

    #[test]
    fn a_notice_never_outlives_the_hub() {
        let mut n = Notices::new(vec![due("a", "api2:none"), due("b", "api2:none")], &BTreeMap::new());
        let a = next_raise(&mut n).expect("raised on the hub");
        assert_eq!(n.step(true, 1), Act::None, "its popup is up");
        assert_eq!(n.left(Ours::Top, false), Act::None);
        assert_eq!(n.left(Ours::Top, true), Act::Close(a.clone()));
        for _ in 0..OPEN_FRAMES {
            assert_eq!(n.left(Ours::Top, true), Act::None);
        }
        assert_eq!(n.left(Ours::Top, true), Act::Close(a.clone()));
        for _ in 0..200 {
            assert_eq!(n.left(Ours::Absent, true), Act::None);
        }
        assert!(!n.closing());
        assert_eq!(next_raise(&mut n), Some(a.clone()));
        assert_eq!(n.left(Ours::Absent, true), Act::None);
        assert_eq!(next_raise(&mut n), Some(a.clone()));
        assert_eq!(n.step(true, 1), Act::None);
        for _ in 0..100 {
            assert_eq!(n.left(Ours::Under, true), Act::None);
        }
        assert_eq!(n.left(Ours::Top, true), Act::Close(a.clone()));
        assert!(n.closing());
        assert_eq!(n.left(Ours::Absent, true), Act::None);
        assert_eq!(next_raise(&mut n), Some(a.clone()));
        assert_eq!(n.step(true, 1), Act::None);
        assert_eq!(n.step(true, 0), Act::Record(a));
        assert_eq!(next_raise(&mut n).map(|d| d.package), Some("b".into()));
    }

    #[test]
    fn a_popup_that_never_opens_stops_the_notices() {
        let mut n = Notices::new(vec![due("a", "api2:none"), due("b", "api2:none")], &BTreeMap::new());
        assert!(matches!(n.step(true, 0), Act::Raise(_)));
        let acts: Vec<Act> = (0..=OPEN_FRAMES).map(|_| n.step(true, 0)).collect();
        assert_eq!(acts.last(), Some(&Act::GiveUp));
        assert_eq!(next_raise(&mut n), None);
    }
}
