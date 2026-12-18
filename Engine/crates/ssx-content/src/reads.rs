use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use crate::{ContentId, Kind};

// PORT(choice): 4 096 ids per recording (measured in the game: an equipment icon's render reads 14 or 15 ids, its
// look on the whole dressed wearer 43 to 50: the rider, the parts' models, materials and textures); a recording that
// reads more is not kept, so a render it belongs to is not reused. The console had no rendered textures.
pub const MAX_READS: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    pub ids: BTreeSet<ContentId>,
    pub kinds: BTreeSet<Kind>,
    pub overflow: bool,
}

impl Reads {
    fn add(&mut self, id: &ContentId) {
        if self.ids.contains(id) {
            return;
        }
        if self.ids.len() >= MAX_READS {
            self.overflow = true;
            return;
        }
        self.ids.insert(id.clone());
    }
}

#[derive(Clone, Default)]
pub struct Recorder(Arc<Inner>);

#[derive(Default)]
struct Inner {
    reads: Mutex<Reads>,
    outer: Option<Recorder>,
}

thread_local! {
    static CURRENT: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

pub struct Entered(Option<Recorder>);

impl Drop for Entered {
    fn drop(&mut self) {
        let previous = self.0.take();
        CURRENT.with(|c| *c.borrow_mut() = previous);
    }
}

impl Recorder {
    pub fn enter(&self) -> Entered {
        Entered(CURRENT.with(|c| c.borrow_mut().replace(self.clone())))
    }

    pub fn reads(&self) -> Reads {
        self.0.reads.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn with(&self, f: &impl Fn(&mut Reads)) {
        f(&mut self.0.reads.lock().unwrap_or_else(PoisonError::into_inner));
        if let Some(outer) = &self.0.outer {
            outer.with(f);
        }
    }
}

pub fn current() -> Option<Recorder> {
    CURRENT.with(|c| c.borrow().clone())
}

pub fn note(id: &ContentId) {
    CURRENT.with(|c| {
        if let Some(r) = &*c.borrow() {
            r.with(&|reads: &mut Reads| reads.add(id));
        }
    });
}

pub fn note_kind(kind: Kind) {
    CURRENT.with(|c| {
        if let Some(r) = &*c.borrow() {
            r.with(&|reads: &mut Reads| {
                reads.kinds.insert(kind);
            });
        }
    });
}

pub fn paused<T>(f: impl FnOnce() -> T) -> T {
    let _back = Entered(CURRENT.with(|c| c.borrow_mut().take()));
    f()
}

pub fn record<T>(f: impl FnOnce() -> T) -> (T, Reads) {
    let recorder = Recorder(Arc::new(Inner { reads: Mutex::default(), outer: current() }));
    let out = {
        let _in = recorder.enter();
        f()
    };
    (out, recorder.reads())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_read_is_not_recorded_and_the_recording_goes_on_after() {
        let ((), reads) = record(|| {
            note(&id("ssx:texture/a"));
            paused(|| note(&id("ssx:texture/cache")));
            note(&id("ssx:texture/b"));
        });
        let ids: Vec<&str> = reads.ids.iter().map(ContentId::as_str).collect();
        assert_eq!(ids, ["ssx:texture/a", "ssx:texture/b"]);
    }

    fn id(s: &str) -> ContentId {
        s.parse().unwrap()
    }

    #[test]
    fn records_this_thread_and_entered_threads_only() {
        let ((), reads) = record(|| {
            note(&id("ssx:texture/a"));
            note_kind(Kind::Gear);
            let r = current().unwrap();
            std::thread::scope(|s| {
                s.spawn(|| {
                    let _in = r.enter();
                    note(&id("ssx:texture/b"));
                });
                s.spawn(|| note(&id("ssx:texture/not_entered")));
            });
        });
        let ids: Vec<String> = reads.ids.iter().map(ToString::to_string).collect();
        assert_eq!(ids, ["ssx:texture/a", "ssx:texture/b"]);
        assert_eq!(reads.kinds.into_iter().collect::<Vec<_>>(), [Kind::Gear]);
        assert!(current().is_none(), "the recording ends with its work");
        note(&id("ssx:texture/after"));
    }

    #[test]
    fn nested_recordings_feed_the_outer_one() {
        let ((), outer) = record(|| {
            note(&id("ssx:texture/a"));
            let ((), inner) = record(|| note(&id("ssx:texture/b")));
            assert_eq!(inner.ids.len(), 1);
            note(&id("ssx:texture/c"));
        });
        assert_eq!(outer.ids.len(), 3, "{outer:?}");
    }

    #[test]
    fn overflow_is_marked() {
        let ((), reads) = record(|| {
            for i in 0..=MAX_READS {
                note(&id(&format!("ssx:texture/t{i}")));
            }
        });
        assert_eq!(reads.ids.len(), MAX_READS);
        assert!(reads.overflow);
    }
}
