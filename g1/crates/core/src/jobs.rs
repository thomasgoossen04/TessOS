//! The job pool behind g1's parallelism: one process-wide set of worker threads, started on first
//! use, that runs jobs from a shared queue. `scope`, `spawn` and the `parallel_*` functions hand it
//! work. A thread that waits for a job runs queued jobs in the meantime, so waiting inside a job
//! never deadlocks the pool, and with zero workers every job runs inline when it is started.

use std::any::Any;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

type Task = Box<dyn FnOnce() + Send>;
type Panic = Box<dyn Any + Send>;

const UNSET: usize = usize::MAX;

static WORKERS: OnceLock<Workers> = OnceLock::new();
static REQUESTED: AtomicUsize = AtomicUsize::new(UNSET);

struct Workers {
    queue: Mutex<VecDeque<Task>>,
    wake: Condvar,
    count: usize,
}

fn workers() -> &'static Workers {
    WORKERS.get_or_init(Workers::start)
}

impl Workers {
    fn start() -> Workers {
        let wanted = requested_count();
        let mut count = 0;
        for i in 0..wanted {
            let spawned = std::thread::Builder::new()
                .name(format!("g1-worker-{i}"))
                .spawn(|| workers().work());
            if spawned.is_err() {
                break;
            }
            count += 1;
        }
        Workers {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            count,
        }
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<Task>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sleep<'a>(&self, queue: MutexGuard<'a, VecDeque<Task>>) -> MutexGuard<'a, VecDeque<Task>> {
        self.wake
            .wait(queue)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        loop {
            let task = {
                let mut queue = self.lock();
                loop {
                    if let Some(task) = queue.pop_front() {
                        break task;
                    }
                    queue = self.sleep(queue);
                }
            };
            task();
        }
    }

    fn submit(&self, task: Task) {
        if self.count == 0 {
            task();
            return;
        }
        self.lock().push_back(task);
        self.wake.notify_one();
    }

    fn wait_until(&self, done: &dyn Fn() -> bool) {
        loop {
            let task = {
                let mut queue = self.lock();
                loop {
                    if done() {
                        return;
                    }
                    if let Some(task) = queue.pop_front() {
                        break task;
                    }
                    queue = self.sleep(queue);
                }
            };
            task();
        }
    }

    fn notify_finished(&self) {
        let _queue = self.lock();
        self.wake.notify_all();
    }
}

fn requested_count() -> usize {
    let requested = REQUESTED.load(Ordering::Relaxed);
    if requested != UNSET {
        return requested;
    }
    if let Some(n) = std::env::var("G1_WORKERS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
    {
        return n;
    }
    std::thread::available_parallelism().map_or(0, |n| n.get() - 1)
}

/// The number of worker threads in the job pool. The thread that starts or waits for work always
/// helps, so up to `worker_count() + 1` jobs run at once. Starts the pool if it isn't running.
pub fn worker_count() -> usize {
    workers().count
}

/// Sets the number of worker threads. Overrides the `G1_WORKERS` environment variable and the
/// default of one less than the number of cores. `0` runs every job inline on the thread that starts
/// it.
///
/// Panics if the pool is already running: call it at the start of `main`, before any parallel work.
pub fn set_worker_count(count: usize) {
    assert!(
        WORKERS.get().is_none(),
        "set_worker_count must be called before the job pool starts"
    );
    REQUESTED.store(count, Ordering::Relaxed);
}

struct JobState<T, E> {
    done: AtomicBool,
    result: Mutex<Option<Result<T, E>>>,
}

impl<T, E> JobState<T, E> {
    fn new() -> Arc<Self> {
        Arc::new(JobState {
            done: AtomicBool::new(false),
            result: Mutex::new(None),
        })
    }

    fn finish(&self, result: Result<T, E>) {
        *self.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
        self.done.store(true, Ordering::Release);
    }

    fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    fn wait(&self) -> Result<T, E> {
        workers().wait_until(&|| self.is_done());
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("a finished job holds its result until it is waited for")
    }
}

/// A job started with [`spawn`]. It runs whether or not anyone waits for it.
pub struct Job<T> {
    state: Arc<JobState<T, Panic>>,
}

impl<T> Job<T> {
    /// Blocks until the job has finished and returns its result, running other jobs while it
    /// waits. If the job panicked, the panic continues here.
    pub fn wait(self) -> T {
        match self.state.wait() {
            Ok(value) => value,
            Err(payload) => panic::resume_unwind(payload),
        }
    }

    pub fn is_done(&self) -> bool {
        self.state.is_done()
    }
}

/// Runs `f` as a job on the pool. It may not borrow local data; use [`scope`] for that.
pub fn spawn<F, T>(f: F) -> Job<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let state = JobState::new();
    let job_state = Arc::clone(&state);
    workers().submit(Box::new(move || {
        job_state.finish(panic::catch_unwind(AssertUnwindSafe(f)));
        drop(job_state);
        workers().notify_finished();
    }));
    Job { state }
}

/// The handle `scope` passes to its closure, used to start jobs that may borrow from outside the
/// scope.
pub struct Scope<'scope, 'env: 'scope> {
    pending: AtomicUsize,
    panic: Mutex<Option<Panic>>,
    _scope: PhantomData<&'scope mut &'scope ()>,
    _env: PhantomData<&'env mut &'env ()>,
}

/// A job started with [`Scope::spawn`].
pub struct ScopedJob<'scope, T> {
    state: Arc<JobState<T, ()>>,
    _scope: PhantomData<&'scope ()>,
}

struct WaitedForPanickedJob;

impl<T> ScopedJob<'_, T> {
    /// Blocks until the job has finished and returns its result, running other jobs while it
    /// waits. If the job panicked, this panics too, and `scope` then continues with the job's own
    /// panic.
    pub fn wait(self) -> T {
        match self.state.wait() {
            Ok(value) => value,
            Err(()) => panic::resume_unwind(Box::new(WaitedForPanickedJob)),
        }
    }

    pub fn is_done(&self) -> bool {
        self.state.is_done()
    }
}

impl<'scope> Scope<'scope, '_> {
    /// Runs `f` as a job on the pool. It may borrow anything that outlives the scope; the scope
    /// waits for it before it returns.
    pub fn spawn<F, T>(&'scope self, f: F) -> ScopedJob<'scope, T>
    where
        F: FnOnce() -> T + Send + 'scope,
        T: Send + 'scope,
    {
        let state = JobState::new();
        let job_state = Arc::clone(&state);
        let pending = &self.pending;
        let panic_slot = &self.panic;
        pending.fetch_add(1, Ordering::Relaxed);
        let task: Box<dyn FnOnce() + Send + 'scope> = Box::new(move || {
            match panic::catch_unwind(AssertUnwindSafe(f)) {
                Ok(value) => job_state.finish(Ok(value)),
                Err(payload) => {
                    let mut slot = panic_slot.lock().unwrap_or_else(PoisonError::into_inner);
                    slot.get_or_insert(payload);
                    drop(slot);
                    job_state.finish(Err(()));
                }
            }
            drop(job_state);
            pending.fetch_sub(1, Ordering::Release);
            workers().notify_finished();
        });
        // SAFETY: `scope` does not return, normally or by unwinding, until `pending` is zero, and a
        // task touches nothing it borrowed after its `fetch_sub`. Everything the task borrows for
        // `'scope` therefore outlives the task, even though the queue stores it as `'static`.
        let task: Task = unsafe { std::mem::transmute(task) };
        workers().submit(task);
        ScopedJob {
            state,
            _scope: PhantomData,
        }
    }
}

/// Runs `f`, which can start jobs that borrow local data with [`Scope::spawn`], and returns once
/// every one of those jobs has finished.
///
/// If a job panics and nothing else does, `scope` panics with that job's panic after all jobs have
/// finished.
///
/// ```
/// let data = [1, 2, 3, 4, 5, 6];
/// let (left, right) = data.split_at(3);
/// let total = g1_core::scope(|s| {
///     let job = s.spawn(|| left.iter().sum::<i32>());
///     right.iter().sum::<i32>() + job.wait()
/// });
/// assert_eq!(total, 21);
/// ```
pub fn scope<'env, F, R>(f: F) -> R
where
    F: for<'scope> FnOnce(&'scope Scope<'scope, 'env>) -> R,
{
    let scope = Scope {
        pending: AtomicUsize::new(0),
        panic: Mutex::new(None),
        _scope: PhantomData,
        _env: PhantomData,
    };
    let result = panic::catch_unwind(AssertUnwindSafe(|| f(&scope)));
    workers().wait_until(&|| scope.pending.load(Ordering::Acquire) == 0);
    let job_panic = scope
        .panic
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(payload) = job_panic {
        panic::resume_unwind(payload);
    }
    match result {
        Ok(value) => value,
        Err(payload) => panic::resume_unwind(payload),
    }
}

/// Runs `a` and `b`, possibly at the same time, and returns both results.
pub fn join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    scope(|s| {
        let job = s.spawn(b);
        let ra = a();
        (ra, job.wait())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn spawn_returns_the_result() {
        let job = spawn(|| 6 * 7);
        assert_eq!(job.wait(), 42);
    }

    #[test]
    fn scope_waits_for_every_job() {
        let counter = AtomicU32::new(0);
        scope(|s| {
            for _ in 0..100 {
                s.spawn(|| counter.fetch_add(1, Ordering::Relaxed));
            }
        });
        assert_eq!(counter.load(Ordering::Relaxed), 100);
    }

    #[test]
    fn scoped_jobs_can_write_disjoint_borrows() {
        let mut data = vec![0u32; 8];
        let (left, right) = data.split_at_mut(4);
        scope(|s| {
            s.spawn(|| left.fill(1));
            s.spawn(|| right.fill(2));
        });
        assert_eq!(data, [1, 1, 1, 1, 2, 2, 2, 2]);
    }

    #[test]
    fn nested_scopes_do_not_deadlock() {
        let total = AtomicU32::new(0);
        scope(|s| {
            for _ in 0..16 {
                s.spawn(|| {
                    scope(|inner| {
                        for _ in 0..16 {
                            inner.spawn(|| total.fetch_add(1, Ordering::Relaxed));
                        }
                    });
                });
            }
        });
        assert_eq!(total.load(Ordering::Relaxed), 256);
    }

    #[test]
    fn join_returns_both_results() {
        assert_eq!(join(|| 1, || "two"), (1, "two"));
    }

    #[test]
    fn a_panicking_scoped_job_panics_the_scope_with_its_message() {
        let result = panic::catch_unwind(|| {
            scope(|s| {
                s.spawn(|| panic!("job failed"));
            })
        });
        let payload = result.expect_err("the scope should panic");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"job failed"));
    }

    #[test]
    fn waiting_for_a_panicked_scoped_job_gives_the_job_panic() {
        let result = panic::catch_unwind(|| {
            scope(|s| {
                let job = s.spawn(|| -> u32 { panic!("job failed") });
                job.wait()
            })
        });
        let payload = result.expect_err("the scope should panic");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"job failed"));
    }

    #[test]
    fn waiting_for_a_panicked_job_panics() {
        let job = spawn(|| -> u32 { panic!("job failed") });
        let result = panic::catch_unwind(AssertUnwindSafe(|| job.wait()));
        assert!(result.is_err());
    }

    #[test]
    #[should_panic(expected = "before the job pool starts")]
    fn set_worker_count_after_start_panics() {
        worker_count();
        set_worker_count(1);
    }
}
