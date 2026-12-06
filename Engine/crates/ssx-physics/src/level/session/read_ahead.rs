use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::Result;

use crate::nis::IntroAssets;

#[derive(Debug)]
pub struct ReadAhead<T>(Arc<Mutex<ReadState<T>>>);

#[derive(Debug)]
enum ReadState<T> {
    NotStarted,
    Reading(JoinHandle<Result<T>>),
    Read(Result<T, String>),
}

impl<T> Clone for ReadAhead<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for ReadAhead<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(ReadState::NotStarted)))
    }
}

impl<T: Clone + Send + 'static> ReadAhead<T> {
    pub fn start(&self, name: &str, read: impl FnOnce() -> Result<T> + Send + 'static) -> Result<()> {
        let mut g = self.0.lock().map_err(|_| anyhow::anyhow!("{name}: a reader panicked"))?;
        if matches!(*g, ReadState::NotStarted) {
            // PORT(choice): the read runs on a thread of its own and the bind waits for it (`take`), so no frame waits
            // for the disc while the ride goes on; the console starts the bundles' load in the `DO_PlayNis` node's
            // constructor (0x824E7038 → 0x824E6FD8 → `AnimBundle_LoadByName` 0x82AB0D48) as the objectives are built.
            *g = ReadState::Reading(std::thread::Builder::new().name(name.into()).spawn(read)?);
        }
        Ok(())
    }

    pub fn take(&self, read_now: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut g = self.0.lock().map_err(|_| anyhow::anyhow!("a reader panicked"))?;
        let read = match std::mem::replace(&mut *g, ReadState::NotStarted) {
            ReadState::NotStarted => read_now(),
            ReadState::Reading(t) => t.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the reader panicked"))),
            ReadState::Read(r) => r.map_err(|e| anyhow::anyhow!(e)),
        };
        *g = ReadState::Read(read.as_ref().map(T::clone).map_err(|e| format!("{e:#}")));
        read
    }

    pub fn started(&self) -> bool {
        self.0.lock().is_ok_and(|g| !matches!(*g, ReadState::NotStarted))
    }
}

#[derive(Clone, Debug)]
pub struct SequenceNis {
    pub binding: String,
    big_root: PathBuf,
    event: String,
    character: String,
    assets: ReadAhead<Arc<IntroAssets>>,
}

impl SequenceNis {
    pub fn new(big_root: &Path, event: &str, character: &str, binding: &str) -> Self {
        Self {
            binding: binding.to_string(),
            big_root: big_root.to_path_buf(),
            event: event.to_string(),
            character: character.to_string(),
            assets: ReadAhead::default(),
        }
    }

    pub fn read_ahead(&self) -> Result<()> {
        let (root, event, character, binding) =
            (self.big_root.clone(), self.event.clone(), self.character.clone(), self.binding.clone());
        self.assets.start(&format!("nis-{}", self.binding), move || {
            crate::outro::prepare_sequence(&root, &event, &character, "", &binding)
        })
    }

    pub fn take(&self) -> Result<Arc<IntroAssets>> {
        self.assets
            .take(|| crate::outro::prepare_sequence(&self.big_root, &self.event, &self.character, "", &self.binding))
    }

    pub fn read_started(&self) -> bool {
        self.assets.started()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_ahead_runs_once_and_keeps_its_result() {
        let r: ReadAhead<u32> = ReadAhead::default();
        assert!(!r.started());
        r.start("test-read", || Ok(7)).expect("started");
        assert!(r.started());
        r.start("test-read", || Ok(8)).expect("a second start reads nothing");
        assert_eq!(r.take(|| Ok(9)).expect("read"), 7);
        assert!(r.started());
        assert_eq!(r.clone().take(|| Ok(9)).expect("kept"), 7, "clones share the result");
        let n: ReadAhead<u32> = ReadAhead::default();
        assert_eq!(n.take(|| Ok(3)).expect("read now"), 3);
        let f: ReadAhead<u32> = ReadAhead::default();
        f.start("test-fail", || Err(anyhow::anyhow!("no bundle"))).expect("started");
        assert!(f.take(|| Ok(1)).is_err() && f.take(|| Ok(1)).is_err());
    }
}
