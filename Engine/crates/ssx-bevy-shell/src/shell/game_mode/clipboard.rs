use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bevy::clipboard::{Clipboard, ClipboardError, ClipboardRead};
use bevy::platform::sync::Mutex;
use bevy::prelude::{Resource, warn};

mod paste;
pub(super) use paste::{Pasting, Typed};

// PORT(choice): the clipboard has a thread of its own, for reading it can hold the reader: the program that copied
// serves the text, and one that hangs is waited for 4 s on X11 and without a limit on Wayland (arboard 3.6.1), which on
// the game's thread would stop the picture. An answer is waited for 2 s; then a link counts as not copied and a paste is
// given up. The console had no clipboard.
const LIMIT: Duration = Duration::from_secs(2);

// PORT(choice): Windows lets one program open the clipboard at a time. arboard tries six times, 5 ms apart, and then says
// it is taken; it is asked again every 50 ms until 0.2 s before the 2 s are over, so that this is the answer then. The
// console had no clipboard.
const PAUSE: Duration = Duration::from_millis(50);

// PORT(choice): the game's end waits 0.3 s at most for the thread, which on X11 hands a copied text to the desktop's
// clipboard manager then (arboard gives that 100 ms); a thread a hanging program holds is left. The console had no
// clipboard.
const END: Duration = Duration::from_millis(300);

pub(super) trait Board {
    fn copy(&mut self, text: &str) -> Result<(), ClipboardError>;
    fn text(&mut self) -> Result<String, ClipboardError>;
}

impl Board for Clipboard {
    fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.set_text(text)
    }

    fn text(&mut self) -> Result<String, ClipboardError> {
        self.fetch_text().poll_result().unwrap_or(Err(ClipboardError::ContentNotAvailable))
    }
}

type Open = Arc<dyn Fn() -> Box<dyn Board> + Send + Sync>;

#[derive(Resource)]
pub(super) struct SystemClipboard {
    open: Open,
    thread: Option<(Sender<Job>, JoinHandle<()>)>,
}

impl Default for SystemClipboard {
    fn default() -> Self {
        Self::on(Arc::new(|| Box::new(Clipboard::default())))
    }
}

pub(super) struct Asked<T> {
    answer: ClipboardRead<T>,
    until: Instant,
}

impl<T> Asked<T> {
    pub(super) fn poll(&mut self) -> Option<Result<T, ClipboardError>> {
        self.answer.poll_result().or_else(|| {
            let late = Instant::now() >= self.until;
            late.then(|| Err(ClipboardError::Unknown { description: format!("no answer within {LIMIT:?}") }))
        })
    }
}

enum Job {
    Copy(String, Order<()>),
    Text(Order<String>),
}

struct Order<T> {
    answer: Arc<Mutex<Option<Result<T, ClipboardError>>>>,
    until: Instant,
}

impl<T> Order<T> {
    fn new() -> (Order<T>, Asked<T>) {
        let (answer, until) = (Arc::new(Mutex::new(None)), Instant::now() + LIMIT);
        (Order { answer: answer.clone(), until }, Asked { answer: ClipboardRead::Pending(answer), until })
    }

    fn fill(self, mut ask: impl FnMut() -> Result<T, ClipboardError>) -> bool {
        if Instant::now() >= self.until {
            return true;
        }
        let answer = loop {
            match ask() {
                Err(ClipboardError::ClipboardOccupied) if Instant::now() + PAUSE * 4 < self.until => {
                    thread::sleep(PAUSE)
                }
                answer => break answer,
            }
        };
        let there = !matches!(answer, Err(ClipboardError::ClipboardNotSupported));
        if let Ok(mut slot) = self.answer.lock() {
            *slot = Some(answer);
        }
        there
    }
}

impl SystemClipboard {
    fn on(open: Open) -> Self {
        SystemClipboard { open, thread: None }
    }

    pub(super) fn copy(&mut self, text: String) -> Asked<()> {
        let (order, asked) = Order::new();
        self.ask(Job::Copy(text, order));
        asked
    }

    pub(super) fn text(&mut self) -> Asked<String> {
        let (order, asked) = Order::new();
        self.ask(Job::Text(order));
        asked
    }

    fn ask(&mut self, job: Job) {
        if self.thread.as_ref().is_none_or(|(_, thread)| thread.is_finished()) {
            let ((jobs, todo), open) = (mpsc::channel(), self.open.clone());
            match thread::Builder::new().name("clipboard".into()).spawn(move || run(&todo, &open)) {
                Ok(thread) => self.thread = Some((jobs, thread)),
                Err(e) => return warn!("clipboard: its thread did not start: {e}"),
            }
        }
        if self.thread.as_ref().is_some_and(|(jobs, _)| jobs.send(job).is_err()) {
            warn!("clipboard: its thread has ended");
        }
    }
}

impl Drop for SystemClipboard {
    fn drop(&mut self) {
        let Some((jobs, thread)) = self.thread.take() else { return };
        drop(jobs);
        let until = Instant::now() + END;
        while !thread.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn run(jobs: &Receiver<Job>, open: &Open) {
    let mut board: Option<Box<dyn Board>> = None;
    for job in jobs {
        let clipboard = board.get_or_insert_with(|| open());
        let there = match job {
            Job::Copy(text, order) => order.fill(|| clipboard.copy(&text)),
            Job::Text(order) => order.fill(|| clipboard.text()),
        };
        if !there {
            board = None;
        }
    }
}

#[cfg(test)]
mod tests;
