use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::disk::{Files, Found, Real, hash, look};
use crate::types::Hash;

pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ssx-update-{}-{next}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a test folder");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Unsynced;

impl Files for Unsynced {
    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        match look(to)? {
            Found::Nothing => std::fs::rename(from, to),
            _ => Err(io::ErrorKind::AlreadyExists.into()),
        }
    }

    fn move_over(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        match look(to)? {
            Found::Nothing => std::fs::copy(from, to).map(drop),
            _ => Err(io::ErrorKind::AlreadyExists.into()),
        }
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    fn make_folder(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        Real.remove(path)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<bool> {
        Real.remove_folder(path)
    }

    fn runs(&self, path: &Path) -> bool {
        Real.runs(path)
    }

    fn held(&self, _: &io::Error) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Before,
    After,
    During,
}

impl When {
    pub const ALL: [Self; 3] = [Self::Before, Self::After, Self::During];
}

#[derive(Default)]
pub struct Failing {
    cut: Option<(usize, When)>,
    fails: Option<(usize, bool)>,
    launcher: Option<(PathBuf, [Hash; 2])>,
    running: Vec<PathBuf>,
    held: RefCell<BTreeMap<PathBuf, u32>>,
    count: Cell<usize>,
    dead: Cell<bool>,
}

const HELD: &str = "held by another program";

impl Failing {
    pub fn cut_at(operation: usize, when: When) -> Self {
        Self { cut: Some((operation, when)), ..Self::default() }
    }

    pub fn failing_at(operation: usize, done: bool) -> Self {
        Self { fails: Some((operation, done)), ..Self::default() }
    }

    pub fn watching(mut self, launcher: PathBuf, whole: [Hash; 2]) -> Self {
        self.launcher = Some((launcher, whole));
        self
    }

    pub fn running(mut self, program: PathBuf) -> Self {
        self.running.push(program);
        self
    }

    pub fn holding(self, file: PathBuf, tries: u32) -> Self {
        self.held.borrow_mut().insert(file, tries);
        self
    }

    pub fn count(&self) -> usize {
        self.count.get()
    }

    pub fn was_cut(&self) -> bool {
        self.dead.get()
    }

    fn step<T>(&self, paths: &[&Path], writes: Option<&Path>, done: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let off = || io::Error::other("the power is off");
        if self.dead.get() {
            return Err(off());
        }
        for path in paths {
            if let Some(tries) = self.held.borrow_mut().get_mut(*path).filter(|tries| **tries > 0) {
                *tries -= 1;
                return Err(io::Error::other(HELD));
            }
        }
        let now = self.count.replace(self.count.get() + 1);
        let when = self.cut.filter(|(at, _)| *at == now).map(|(_, when)| when);
        self.dead.set(when.is_some());
        if let (Some(When::During), Some(target)) = (when, writes) {
            let mut partial = target.as_os_str().to_owned();
            partial.push(".partial");
            std::fs::write(partial, b"half")?;
        }
        if matches!(when, Some(When::Before | When::During)) {
            return Err(off());
        }
        let fails = self.fails.filter(|(at, _)| *at == now).map(|(_, done)| done);
        let broken = || io::Error::other("the disk reports an error");
        if fails == Some(false) {
            return Err(broken());
        }
        let result = done();
        if let Some((launcher, whole)) = &self.launcher {
            let now = hash(launcher).expect("the launcher's file is readable");
            assert!(now.is_some_and(|now| whole.contains(&now)), "no whole launcher at its name");
        }
        if fails.is_some() {
            return Err(broken());
        }
        if when.is_some() { Err(off()) } else { result }
    }

    fn free(&self, path: &Path) -> io::Result<()> {
        match self.running.iter().any(|program| program == path) {
            true => Err(io::Error::new(io::ErrorKind::PermissionDenied, "it runs")),
            false => Ok(()),
        }
    }
}

impl Files for Failing {
    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step(&[from], None, || Unsynced.move_new(from, to))
    }

    fn move_over(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step(&[from, to], None, || self.free(to).and_then(|()| Unsynced.move_over(from, to)))
    }

    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step(&[], Some(to), || Unsynced.copy_new(from, to))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.step(&[path], Some(path), || Unsynced.write(path, bytes))
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.step(&[path], None, || self.free(path).and_then(|()| Unsynced.remove(path)))
    }

    fn make_folder(&self, path: &Path) -> io::Result<()> {
        self.step(&[], None, || Unsynced.make_folder(path))
    }

    fn remove_folder(&self, path: &Path) -> io::Result<bool> {
        self.step(&[path], None, || Unsynced.remove_folder(path))
    }

    fn runs(&self, path: &Path) -> bool {
        self.running.iter().any(|program| program == path)
    }

    fn held(&self, error: &io::Error) -> bool {
        error.get_ref().is_some_and(|e| e.to_string() == HELD)
    }
}
