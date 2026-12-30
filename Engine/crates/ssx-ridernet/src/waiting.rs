use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use ssx_ridernet_proto::batch;

use crate::client::{Failure, Job};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NotTaken {
    NoRoom,
    Ended,
}

pub(crate) struct Waiting {
    list: Mutex<List>,
    changed: Condvar,
    room: usize,
}

#[derive(Default)]
struct List {
    jobs: VecDeque<(Arc<dyn Job>, usize)>,
    bytes: usize,
    closed: bool,
    ended: bool,
}

impl List {
    fn pop(&mut self) -> Option<Arc<dyn Job>> {
        let (job, bytes) = self.jobs.pop_front()?;
        self.bytes = self.bytes.saturating_sub(bytes);
        Some(job)
    }

    fn first(&mut self) -> Option<&(Arc<dyn Job>, usize)> {
        while self.jobs.front().is_some_and(|(job, _)| job.cancelled()) {
            self.pop();
        }
        self.jobs.front()
    }

    fn sweep(&mut self) {
        self.jobs.retain(|(job, _)| !job.cancelled());
        self.bytes = self.jobs.iter().map(|(_, bytes)| bytes).sum();
    }
}

impl Waiting {
    pub(crate) fn new(room: usize) -> Self {
        Self { list: Mutex::new(List::default()), changed: Condvar::new(), room }
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn add(&self, job: Arc<dyn Job>) -> Result<(), NotTaken> {
        let bytes = job.spec().bytes();
        let mut list = self.list();
        if list.ended {
            return Err(NotTaken::Ended);
        }
        if bytes > self.room.saturating_sub(list.bytes) {
            list.sweep();
            if bytes > self.room.saturating_sub(list.bytes) {
                return Err(NotTaken::NoRoom);
            }
        }
        list.jobs.push_back((job, bytes));
        list.bytes += bytes;
        drop(list);
        self.changed.notify_one();
        Ok(())
    }

    pub(crate) fn next(&self, batches: bool) -> Option<Vec<Arc<dyn Job>>> {
        let mut list = self.list();
        while list.first().is_none() {
            if list.closed {
                return None;
            }
            list = self.changed.wait(list).unwrap_or_else(PoisonError::into_inner);
        }
        let mut turn: Vec<Arc<dyn Job>> = Vec::new();
        let mut bytes = 0;
        while let Some((job, more)) = list.first() {
            let more = *more;
            let ended = turn.last().is_some_and(|last| !last.spec().batched || batch::ends(&last.spec().path));
            let with = batches && job.spec().batched && turn.len() < batch::MAX_ENTRIES;
            if !turn.is_empty() && (ended || !with || bytes + more > batch::MAX_BYTES) {
                break;
            }
            bytes += more;
            turn.extend(list.pop());
        }
        Some(turn)
    }

    pub(crate) fn put_back(&self, jobs: Vec<Arc<dyn Job>>) {
        let mut list = self.list();
        for job in jobs.into_iter().rev() {
            let bytes = job.spec().bytes();
            list.bytes += bytes;
            list.jobs.push_front((job, bytes));
        }
    }

    pub(crate) fn close(&self) {
        self.list().closed = true;
        self.changed.notify_one();
    }

    pub(crate) fn end(&self) {
        let left = {
            let mut list = self.list();
            list.ended = true;
            list.bytes = 0;
            std::mem::take(&mut list.jobs)
        };
        for (job, _) in left {
            job.finish(Err(Failure::Unreachable("the client's worker ended".into())), 0);
        }
    }
}
