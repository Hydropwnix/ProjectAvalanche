use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use super::port_settings::{PortSettings, SaveError, replace_unreadable, save_file};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Popups {
    pub broken: &'static str,
    pub newer: &'static str,
}

#[derive(Debug)]
pub enum Ask {
    Save { base: PortSettings, settings: PortSettings, read: u64, popups: Popups },
    Replace { base: PortSettings, settings: PortSettings, read: u64 },
}

#[derive(Debug)]
pub enum Done {
    Saved { path: PathBuf, settings: PortSettings, read: u64 },
    Replaced { path: PathBuf, aside: PathBuf, settings: PortSettings, read: u64 },
    Unreadable { path: PathBuf, why: String, popup: &'static str },
    Newer { path: PathBuf, newer: ssx_files::newer::Newer, popup: &'static str },
    Failed(String),
}

#[derive(Default)]
struct Pending {
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Pending {
    fn lock(&self) -> MutexGuard<'_, (usize, bool)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answered(&self, asks: usize) {
        let mut s = self.lock();
        s.0 = s.0.saturating_sub(asks);
        drop(s);
        self.changed.notify_all();
    }
}

struct Ended<'a>(&'a Pending);

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        self.0.lock().1 = true;
        self.0.changed.notify_all();
    }
}

pub struct SettingsWriter {
    to: Option<Sender<Ask>>,
    done: Mutex<Receiver<Done>>,
    pending: Arc<Pending>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for SettingsWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsWriter").field("pending", &self.pending.lock().0).finish()
    }
}

impl SettingsWriter {
    pub fn start(path: PathBuf) -> std::io::Result<Self> {
        let (to, from) = mpsc::channel();
        let (answer, done) = mpsc::channel();
        let pending = Arc::new(Pending::default());
        let left = Arc::clone(&pending);
        let worker = std::thread::Builder::new()
            .name("settings-save".into())
            .spawn(move || work(&path, &from, &answer, &left))?;
        Ok(SettingsWriter { to: Some(to), done: Mutex::new(done), pending, worker: Some(worker) })
    }

    pub fn ask(&self, ask: Ask) -> bool {
        let Some(to) = &self.to else { return false };
        self.pending.lock().0 += 1;
        if to.send(ask).is_err() {
            self.pending.answered(1);
            return false;
        }
        true
    }

    pub fn writing(&self) -> bool {
        let (asks, ended) = *self.pending.lock();
        asks > 0 && !ended
    }

    pub fn settle(&self) {
        let mut s = self.pending.lock();
        while s.0 > 0 && !s.1 {
            s = self.pending.changed.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn take_done(&self) -> Vec<Done> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner).try_iter().collect()
    }

    pub fn finish(&mut self) -> bool {
        self.to.take();
        self.worker.take().is_none_or(|w| w.join().is_ok())
    }
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        self.finish();
    }
}

struct Written {
    read: u64,
    base: PortSettings,
    settings: PortSettings,
}

fn work(path: &Path, from: &Receiver<Ask>, answer: &Sender<Done>, pending: &Pending) {
    let _ended = Ended(pending);
    let mut last: Option<Written> = None;
    let mut next = from.recv().ok();
    while let Some(ask) = next.take() {
        let mut taken = 1;
        let ask = match ask {
            Ask::Save { base, mut settings, read, mut popups } => {
                loop {
                    match from.try_recv() {
                        Ok(Ask::Save { settings: s, popups: p, .. }) => {
                            (settings, popups) = (s, p);
                            taken += 1;
                        }
                        Ok(other) => {
                            next = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                Ask::Save { base, settings, read, popups }
            }
            other => other,
        };
        let since = |base: &PortSettings, read: u64| match &last {
            Some(w) if w.read == read && w.base == *base => w.settings.clone(),
            _ => base.clone(),
        };
        let done = match ask {
            Ask::Save { base, settings, read, popups } => match save_file(path, &since(&base, read), &settings) {
                Ok(()) => {
                    last = Some(Written { read, base, settings: settings.clone() });
                    Done::Saved { path: path.to_path_buf(), settings, read }
                }
                Err(SaveError::Unreadable(why)) => {
                    Done::Unreadable { path: path.to_path_buf(), why, popup: popups.broken }
                }
                Err(SaveError::Newer(newer)) => Done::Newer { path: path.to_path_buf(), newer, popup: popups.newer },
                Err(SaveError::Io(e)) => Done::Failed(format!("{e:#}")),
            },
            Ask::Replace { base, settings, read } => match replace_unreadable(path, &settings) {
                Ok(aside) => {
                    last = Some(Written { read, base, settings: settings.clone() });
                    Done::Replaced { path: path.to_path_buf(), aside, settings, read }
                }
                Err(e) => Done::Failed(format!("{e:#}")),
            },
        };
        let _ = answer.send(done);
        pending.answered(taken);
        if next.is_none() {
            next = from.recv().ok();
        }
    }
}

#[cfg(test)]
mod tests;
