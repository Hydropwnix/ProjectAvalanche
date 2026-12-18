use std::sync::Arc;

use crate::limits::Limit;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Override {
    pub package: String,
    pub id: String,
    pub disc: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchScript {
    pub name: String,
    pub source: Arc<[u8]>,
    pub over: Option<Override>,
}

impl BatchScript {
    pub fn disc(name: impl Into<String>, source: Arc<[u8]>) -> Self {
        BatchScript { name: name.into(), source, over: None }
    }

    fn fallback(&self) -> Self {
        match &self.over {
            Some(o) => BatchScript { name: self.name.clone(), source: o.disc.clone(), over: None },
            None => self.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub package: String,
    pub id: String,
    pub cause: Cause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Limit(Limit),
    NoThread,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoThread;

#[derive(Clone, Debug)]
pub struct Guarded<T> {
    pub out: T,
    pub refused: Vec<Refusal>,
    pub scripts: Vec<BatchScript>,
    pub disc_breach: Option<(usize, Limit)>,
}

// PORT(choice): a batch runs on a thread of its own with a 4 MiB stack, so a package's script runs on a stack of a
// known size whoever calls: the deepest a script nests the host's stack (`LUAI_MAXCCALLS` bounds it: 198 levels of
// `string.gsub` with a table whose `__index` calls `string.gsub`, the matcher's 200 levels at each) takes 560 KiB in
// release and 582 KiB in the debug profile, the parser's deepest 419 / 518 KiB (x86-64 Linux, the stack painted; the
// smallest stack that runs it: 576 / 592 KiB); the callers are the game's loader and compute threads (2 MiB, less
// what their own frames hold) and a tool's main thread (1 MiB on Windows). The console runs its batches on the game's
// main thread (runner 0x823775B8), which only ever ran its own scripts.
pub const SCRIPT_STACK: usize = 4 << 20;

// PORT(choice): at most 4 batches run at once (a fifth waits for one to end), so the states that may run a package's
// script hold at most 4 × 16 MiB = 64 MiB together (`Limits::SANDBOX.memory`); the disc's flows run at most 2 at once
// (a launch to two levels' ends, 61 and 125 batches: a level's loader beside its build ahead), and a batch's thread
// costs 0.13 ms median, 1.2 ms at most to start and join (release, development laptop). The console's batches run one
// at a time on its main thread.
pub const SCRIPT_THREADS: usize = 4;

static RUNNING: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());

struct Place;

impl Place {
    fn take() -> Self {
        let (lock, ended) = &RUNNING;
        let mut n = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while *n >= SCRIPT_THREADS {
            n = ended.wait(n).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *n += 1;
        Place
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let (lock, ended) = &RUNNING;
        let mut n = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *n -= 1;
        ended.notify_one();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Here {
    Outside,
    BatchThread,
    Caller,
}

thread_local! {
    static HERE: std::cell::Cell<Here> = const { std::cell::Cell::new(Here::Outside) };
}

#[cfg(test)]
thread_local! {
    static NO_THREADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn spawn_refused() -> bool {
    NO_THREADS.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn spawn_refused() -> bool {
    false
}

pub fn on_script_thread<T: Send>(run: impl Fn() -> T + Sync) -> Result<T, NoThread> {
    match HERE.with(std::cell::Cell::get) {
        Here::BatchThread => return Ok(run()),
        Here::Caller => return Err(NoThread),
        Here::Outside => {}
    }
    let _place = Place::take();
    let run = &run;
    std::thread::scope(|s| {
        let body = move || {
            HERE.with(|h| h.set(Here::BatchThread));
            run()
        };
        let builder = std::thread::Builder::new().name("lua-batch".into()).stack_size(SCRIPT_STACK);
        let t = if spawn_refused() { None } else { builder.spawn_scoped(s, body).ok() };
        let t = t.ok_or(NoThread)?;
        Ok(t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
    })
}

fn listing(batch: &[BatchScript]) -> Vec<(String, Vec<u8>)> {
    batch.iter().map(|s| (s.name.clone(), s.source.to_vec())).collect()
}

pub fn run_guarded<T: Send>(
    scripts: &[BatchScript],
    run: impl Fn(&[(String, Vec<u8>)]) -> (T, Option<(usize, Limit)>) + Sync,
) -> Guarded<T> {
    let mut batch: Vec<BatchScript> = scripts.to_vec();
    let mut refused = Vec::new();
    loop {
        let list = listing(&batch);
        let Ok((out, breach)) = on_script_thread(|| run(&list)) else {
            return on_caller(batch, refused, &run);
        };
        let Some((at, limit)) = breach else {
            return Guarded { out, refused, scripts: batch, disc_breach: None };
        };
        let culprits: Vec<usize> = match batch.get(at).and_then(|s| s.over.as_ref()) {
            Some(_) => vec![at],
            None => (0..batch.len()).filter(|&i| batch[i].over.is_some()).collect(),
        };
        if culprits.is_empty() {
            return Guarded { out, refused, scripts: batch, disc_breach: Some((at, limit)) };
        }
        for i in culprits {
            if let Some(o) = &batch[i].over {
                refused.push(Refusal { package: o.package.clone(), id: o.id.clone(), cause: Cause::Limit(limit) });
            }
            batch[i] = batch[i].fallback();
        }
    }
}

// PORT(choice): without a thread for a batch (the process out of threads, or of memory for a stack) the batch runs on
// its caller's stack with every package override of it refused for that run (a notice each; the packages stay on), so
// no package's script runs on a stack whose size and use the port does not know; the disc's world scripts take at
// most 16 KiB of stack in release and 18 KiB in the debug profile (each alone; the event sweep's 6 851 batches at most
// 14 KiB in release; x86-64 Linux, the stack painted) against the callers' 2 MiB (1 MiB on a Windows main thread).
// Failing the batch instead, as a script error, would leave the level without its objectives or controllers. The
// console's batches run on its main thread and run no package's script.
fn on_caller<T>(
    mut batch: Vec<BatchScript>,
    mut refused: Vec<Refusal>,
    run: &impl Fn(&[(String, Vec<u8>)]) -> (T, Option<(usize, Limit)>),
) -> Guarded<T> {
    for s in &mut batch {
        if let Some(o) = &s.over {
            refused.push(Refusal { package: o.package.clone(), id: o.id.clone(), cause: Cause::NoThread });
            *s = s.fallback();
        }
    }
    let list = listing(&batch);
    struct Leave(Here);
    impl Drop for Leave {
        fn drop(&mut self) {
            HERE.with(|h| h.set(self.0));
        }
    }
    let _leave = Leave(HERE.with(|h| h.replace(Here::Caller)));
    let (out, breach) = run(&list);
    Guarded { out, refused, scripts: batch, disc_breach: breach }
}

#[cfg(test)]
mod tests;
