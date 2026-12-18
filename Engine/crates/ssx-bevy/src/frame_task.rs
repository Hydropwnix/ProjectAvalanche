use std::sync::{Arc, Mutex, PoisonError};

use bevy::tasks::{ComputeTaskPool, Task, TaskPool};

type Joined<S, O> = std::thread::Result<(Box<S>, O)>;

type Work<S, O> = Box<dyn FnOnce() -> Joined<S, O> + Send>;

struct Flight<S, O> {
    work: Arc<Mutex<Option<Work<S, O>>>>,
    task: Task<Joined<S, O>>,
}

fn take<S, O>(work: &Mutex<Option<Work<S, O>>>) -> Option<Work<S, O>> {
    work.lock().unwrap_or_else(PoisonError::into_inner).take()
}

pub struct FrameTask<S: Send + 'static, O: Send + 'static> {
    state: Option<Box<S>>,
    flight: Option<Flight<S, O>>,
    done: Option<O>,
}

impl<S: Send + 'static, O: Send + 'static> FrameTask<S, O> {
    pub fn new(state: S) -> Self {
        FrameTask { state: Some(Box::new(state)), flight: None, done: None }
    }

    pub fn settle(&mut self) -> Option<&mut S> {
        if let Some(Flight { work, task }) = self.flight.take() {
            let joined = match take(&work) {
                Some(work) => {
                    drop(task);
                    work()
                }
                None => bevy::tasks::block_on(task),
            };
            match joined {
                Ok((state, out)) => {
                    self.state = Some(state);
                    self.done = Some(out);
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        self.state.as_deref_mut()
    }

    // PORT(choice): the work goes to Bevy's compute pool, and whichever thread comes to it first runs it, once: a pool
    // thread that starts the task, or the join (`settle`), which then runs it on its own thread and drops the task; a
    // join that finds it taken waits for the thread that runs it. So no join waits for work that no thread has
    // started. Bevy 0.20's `block_on` (futures-lite 2.6.1) parks its thread and runs no task; only the pool's threads
    // and threads inside a `TaskPool::scope` run the pool's queue; the port's pool has one thread with one or two CPUs
    // (`level::compute_threads`). With `block_on` alone the helicopter's `update`, taken on that thread by the render
    // world's `collect_meshes_for_gpu_building` scope, waited for its snapshot still queued, and the viewer's ride on
    // one CPU stopped for good in 4 of 30 runs (0 of 50 with this join). Bevy's scope as the join was not taken: it
    // runs other tasks, up to 200 (async-executor 1.14), before it looks at its own again. The work, its order and its
    // results are the same on any thread. The console had no task pool.
    pub fn spawn(&mut self, work: impl FnOnce(&mut S) -> O + Send + 'static) {
        self.spawn_on(ComputeTaskPool::get_or_init(TaskPool::default), work);
    }

    fn spawn_on(&mut self, pool: &TaskPool, work: impl FnOnce(&mut S) -> O + Send + 'static) {
        self.settle();
        let Some(mut state) = self.state.take() else { return };
        let work: Work<S, O> = Box::new(move || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let out = work(&mut state);
                (state, out)
            }))
        });
        let work = Arc::new(Mutex::new(Some(work)));
        let handed = Arc::clone(&work);
        let task = pool.spawn(async move {
            match take(&handed) {
                Some(work) => work(),
                None => std::future::pending().await,
            }
        });
        self.flight = Some(Flight { work, task });
    }

    pub fn pending(&self) -> bool {
        self.flight.is_some() || self.done.is_some()
    }

    pub fn take_done(&mut self) -> Option<O> {
        self.done.take()
    }
}

#[cfg(test)]
mod tests {
    use super::FrameTask;
    use bevy::tasks::{TaskPool, TaskPoolBuilder};
    use std::sync::{Arc, Barrier, Mutex, mpsc};
    use std::thread::ThreadId;
    use std::time::Duration;

    const BOUND: Duration = Duration::from_secs(30);

    fn pool(threads: usize) -> Arc<TaskPool> {
        Arc::new(TaskPoolBuilder::new().num_threads(threads).thread_name("frame task test".to_string()).build())
    }

    #[derive(Clone, Default)]
    struct Runs(Arc<Mutex<Vec<ThreadId>>>);

    impl Runs {
        fn note(&self) {
            self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(std::thread::current().id());
        }

        fn threads(&self) -> Vec<ThreadId> {
            self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        }
    }

    fn hold(pool: &TaskPool) -> (mpsc::Sender<()>, bevy::tasks::Task<()>) {
        let (held_tx, held) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let holder = pool.spawn(async move {
            let _ = held_tx.send(());
            let _ = release_rx.recv_timeout(BOUND);
        });
        held.recv_timeout(BOUND).expect("the pool's thread did not take the holder");
        (release, holder)
    }

    type AfterJoin = (Option<usize>, Option<usize>);

    fn joins_inside_scope(threads: usize) -> Result<Vec<AfterJoin>, mpsc::RecvTimeoutError> {
        let pool = pool(threads);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let all_in = Barrier::new(threads);
            let joined = pool.scope_with_executor(false, None, |s| {
                for k in 0..threads {
                    let (all_in, pool) = (&all_in, &*pool);
                    s.spawn(async move {
                        all_in.wait();
                        let mut task = FrameTask::new(k);
                        task.spawn_on(pool, |n| {
                            *n += 100;
                            *n
                        });
                        let state = task.settle().copied();
                        (state, task.take_done())
                    });
                }
            });
            let _ = tx.send(joined);
        });
        rx.recv_timeout(BOUND)
    }

    #[test]
    fn join_on_the_only_pool_thread() {
        let joined = joins_inside_scope(1).expect("deadlock: the pool's one thread waits for its own queued task");
        assert_eq!(joined, vec![(Some(100), Some(100))]);
    }

    #[test]
    fn joins_on_every_pool_thread() {
        let joined = joins_inside_scope(4).expect("deadlock: every pool thread waits for a queued task");
        assert_eq!(joined, (0..4).map(|k| (Some(k + 100), Some(k + 100))).collect::<Vec<_>>());
    }

    #[test]
    fn settle_takes_the_work() {
        let pool = pool(1);
        let (release, holder) = hold(&pool);
        let runs = Runs::default();
        let mut task = FrameTask::new(1usize);
        let noted = runs.clone();
        task.spawn_on(&pool, move |n| {
            noted.note();
            *n += 1;
            *n
        });
        assert_eq!(task.settle().copied(), Some(2));
        assert_eq!(task.take_done(), Some(2));
        let _ = release.send(());
        bevy::tasks::block_on(holder);
        assert_eq!(runs.threads(), vec![std::thread::current().id()]);
    }

    #[test]
    fn a_pool_thread_takes_the_work_while_settle_waits() {
        let pool = pool(1);
        let runs = Runs::default();
        let (started_tx, started) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let mut task = FrameTask::new(1usize);
        let noted = runs.clone();
        task.spawn_on(&pool, move |n| {
            noted.note();
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(BOUND);
            *n += 1;
            *n
        });
        started.recv_timeout(BOUND).expect("the pool's thread did not start the work");
        let (entering_tx, entering) = mpsc::channel();
        let (joined_tx, joined) = mpsc::channel();
        let joiner = std::thread::spawn(move || {
            let _ = entering_tx.send(());
            let state = task.settle().copied();
            let _ = joined_tx.send((state, task.take_done()));
        });
        entering.recv_timeout(BOUND).expect("the joining thread did not start");
        assert!(joined.try_recv().is_err(), "the join returned while the work was still held");
        let _ = release.send(());
        assert_eq!(joined.recv_timeout(BOUND).expect("the join did not return"), (Some(2), Some(2)));
        let threads = runs.threads();
        assert_eq!(threads.len(), 1);
        assert_ne!(threads[0], joiner.thread().id());
        assert_ne!(threads[0], std::thread::current().id());
        assert!(joiner.join().is_ok());
    }

    #[test]
    fn a_panic_in_the_joins_own_run_goes_on() {
        let pool = pool(1);
        let (release, holder) = hold(&pool);
        let runs = Runs::default();
        let mut task = FrameTask::<usize, ()>::new(0);
        let noted = runs.clone();
        task.spawn_on(&pool, move |_| {
            noted.note();
            panic!("the frame task's own panic");
        });
        let joined = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task.settle().is_some()));
        assert!(joined.is_err(), "the work's panic goes on in the join");
        assert!(task.settle().is_none());
        let _ = release.send(());
        bevy::tasks::block_on(holder);
        assert_eq!(runs.threads(), vec![std::thread::current().id()]);
    }

    #[test]
    fn a_panic_on_the_pool_thread_goes_on_in_the_join() {
        let pool = pool(1);
        let runs = Runs::default();
        let (started_tx, started) = mpsc::channel();
        let mut task = FrameTask::<usize, ()>::new(0);
        let noted = runs.clone();
        task.spawn_on(&pool, move |_| {
            noted.note();
            let _ = started_tx.send(());
            panic!("the frame task's own panic");
        });
        started.recv_timeout(BOUND).expect("the pool's thread did not start the work");
        let joined = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task.settle().is_some()));
        assert!(joined.is_err(), "the work's panic goes on in the join");
        assert!(task.settle().is_none());
        let threads = runs.threads();
        assert_eq!(threads.len(), 1);
        assert_ne!(threads[0], std::thread::current().id());
    }
}
