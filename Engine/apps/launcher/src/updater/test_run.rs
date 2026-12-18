use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use eframe::egui;
use ssx_update::disk::{Files, Real};
use ssx_update::types::Channel;

use super::{Goal, Updates, Work};

const STEPS: &str = "SSX_UPDATE_TEST_STEPS";
const KILL: &str = "SSX_UPDATE_TEST_KILL";
const THEN: &str = "SSX_UPDATE_TEST_THEN";

fn left() -> &'static Mutex<VecDeque<String>> {
    static LEFT: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    LEFT.get_or_init(|| {
        let steps = std::env::var(STEPS).unwrap_or_default();
        Mutex::new(steps.split(',').map(str::trim).filter(|step| !step.is_empty()).map(str::to_owned).collect())
    })
}

pub fn waits() -> bool {
    !left().lock().unwrap_or_else(PoisonError::into_inner).is_empty()
}

pub fn step(updates: &mut Updates, ctx: &egui::Context) {
    if !matches!(updates.work, Work::Rest) {
        return;
    }
    let Some(step) = left().lock().unwrap_or_else(PoisonError::into_inner).pop_front() else { return };
    let told = updates.told.as_ref().map(|told| (&told.text, &told.detail));
    let looked = updates.looked.as_ref();
    let has =
        looked.and_then(|l| l.step.as_ref()).map(|s| (s.kind, s.id().to_string(), s.download, s.plan.comes.len()));
    let channel = looked.and_then(|looked| looked.here.channel);
    ssx_core::eprintln!("test: {step} (on {channel:?}; has {has:?}; ready {}; said {told:?})", updates.ready.is_some());
    let (word, rest) = step.split_once(' ').unwrap_or((&step, ""));
    match word {
        "news" => updates.look(ctx, Goal::News(Channel::parse(rest))),
        "repair" => updates.look(ctx, Goal::Repair),
        "back" => updates.look(ctx, Goal::Back),
        "parts" => {
            let parts = rest.split(' ').filter_map(|part| part.split_once('='));
            updates.look(ctx, Goal::Parts(parts.map(|(id, on)| (id.to_owned(), on == "on")).collect()));
        }
        "prepare" => updates.prepare(ctx),
        "discard" => updates.discard(ctx),
        "install" => updates.install(ctx),
        "pick" => updates.pick = Channel::parse(rest),
        "ask" => updates.confirm = looked.and_then(|looked| looked.step.clone()),
        "rest" => {}
        _ => ssx_core::eprintln!("test: no such step"),
    }
    ctx.request_repaint();
}

pub fn started_again(launcher: &mut Command) {
    launcher.env_remove(STEPS).env_remove(KILL).env_remove(THEN);
    launcher.args(std::env::var(THEN).unwrap_or_default().split(';').filter(|word| !word.is_empty()));
}

struct Killed {
    at: u32,
    done: AtomicU32,
}

pub fn files() -> &'static dyn Files {
    let at = std::env::var(KILL).ok().and_then(|n| n.parse().ok());
    match at {
        Some(at) => Box::leak(Box::new(Killed { at, done: AtomicU32::new(0) })),
        None => &Real,
    }
}

impl Killed {
    fn step(&self, what: &str, path: &Path) {
        let n = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        if n < self.at {
            return;
        }
        ssx_core::eprintln!("test: killed before operation {n}, {what} {}", path.display());
        let me = std::process::id().to_string();
        let (kill, args) = match cfg!(windows) {
            true => ("taskkill", vec!["/F", "/PID", &me]),
            false => ("kill", vec!["-9", &me]),
        };
        let _ = Command::new(kill).args(args).status();
        loop {
            std::thread::park();
        }
    }
}

impl Files for Killed {
    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step("move", to);
        Real.move_new(from, to)
    }

    fn move_over(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step("move over", to);
        Real.move_over(from, to)
    }

    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step("copy", to);
        Real.copy_new(from, to)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.step("write", path);
        Real.write(path, bytes)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.step("remove", path);
        Real.remove(path)
    }

    fn make_folder(&self, path: &Path) -> io::Result<()> {
        self.step("make the folder", path);
        Real.make_folder(path)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<bool> {
        self.step("remove the folder", path);
        Real.remove_folder(path)
    }

    fn runs(&self, path: &Path) -> bool {
        Real.runs(path)
    }

    fn held(&self, error: &io::Error) -> bool {
        Real.held(error)
    }
}
