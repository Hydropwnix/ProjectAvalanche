use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use super::driver::{Breach, Driver, Step};
use super::{Files, Json};
use crate::game::batch::{NoThread, SCRIPT_STACK};

#[derive(Clone, Debug)]
pub enum Request {
    Start,
    Event(String),
    Complete,
    Settle,
    SetConfiguration(Vec<String>),
    Reload(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub step: Result<Step, Breach>,
    pub configuration: Result<Vec<String>, String>,
    pub waiting: usize,
    pub waiting_text: usize,
    pub async_pending: bool,
    pub memory: usize,
    pub work: u64,
}

impl Reply {
    fn of(d: &mut Driver, step: Result<Step, Breach>, work_before: u64) -> Reply {
        let (memory, work) = d.usage();
        Reply {
            step,
            configuration: d.configuration(),
            waiting: d.waiting(),
            waiting_text: d.waiting_text(),
            async_pending: d.async_pending(),
            memory,
            work: work.saturating_sub(work_before),
        }
    }

    fn stopped() -> Reply {
        Reply {
            step: Err(Breach::new("the front end's Lua thread stopped".into())),
            configuration: Err(String::new()),
            waiting: 0,
            waiting_text: 0,
            async_pending: false,
            memory: 0,
            work: 0,
        }
    }
}

struct Shared(Arc<dyn Files + Send + Sync>);

impl Files for Shared {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.read(path)
    }

    fn json(&self, path: &str) -> Option<Result<Json, String>> {
        self.0.json(path)
    }
}

pub struct NavThread {
    tx: Option<Sender<Request>>,
    rx: Mutex<Receiver<Reply>>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for NavThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NavThread")
    }
}

impl NavThread {
    pub fn spawn(files: Arc<dyn Files + Send + Sync>, actions: Vec<String>) -> Result<(NavThread, Reply), NoThread> {
        let (tx, requests) = channel::<Request>();
        let (answer, rx) = channel::<Reply>();
        let body = move || {
            let files: Rc<dyn Files> = Rc::new(Shared(files));
            let mut d = match Driver::new(files, &actions) {
                Ok(d) => d,
                Err(b) => {
                    let _ = answer.send(Reply { step: Err(b), ..Reply::stopped() });
                    return;
                }
            };
            let step = d.settle();
            let broke = step.is_err();
            if answer.send(Reply::of(&mut d, step, 0)).is_err() || broke {
                return;
            }
            while let Ok(r) = requests.recv() {
                let before = d.usage().1;
                let step = match r {
                    Request::Start => d.start(),
                    Request::Event(e) => d.event(&e),
                    Request::Complete => d.complete(),
                    Request::Settle => d.settle(),
                    Request::SetConfiguration(names) => d.set_configuration(&names),
                    Request::Reload(actions) => d.reload(&actions),
                };
                let broke = step.is_err();
                if answer.send(Reply::of(&mut d, step, before)).is_err() || broke {
                    return;
                }
            }
        };
        let builder = std::thread::Builder::new().name("fe-lua".into()).stack_size(SCRIPT_STACK);
        let handle = builder.spawn(body).map_err(|_| NoThread)?;
        let mut t = NavThread { tx: Some(tx), rx: Mutex::new(rx), handle: Some(handle) };
        let first = t.answer();
        Ok((t, first))
    }

    fn answer(&mut self) -> Reply {
        let r = self.rx.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
        match r {
            Ok(r) => r,
            Err(_) => {
                if let Some(h) = self.handle.take()
                    && let Err(p) = h.join()
                {
                    std::panic::resume_unwind(p);
                }
                Reply::stopped()
            }
        }
    }

    pub fn call(&mut self, r: Request) -> Reply {
        let sent = self.tx.as_ref().is_some_and(|tx| tx.send(r).is_ok());
        if !sent {
            return Reply::stopped();
        }
        self.answer()
    }
}

impl Drop for NavThread {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
