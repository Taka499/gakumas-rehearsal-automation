//! A thread that owns some state and runs jobs on it one at a time, for callers
//! that must never wait forever (#41): on Windows 10 a screen-capture call has
//! been seen to block and never return. A job that takes too long gives its
//! caller [`WorkerStuck`], and the thread is abandoned with its state; the next
//! job starts a new thread. Nothing here knows about capturing, so it is
//! unit-tested without a window.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

/// The job did not finish within its limit (or its thread died), or its turn did
/// not come within the same limit, and then it never ran.
#[derive(Debug, PartialEq, Eq)]
pub struct WorkerStuck;

/// See the module text. `S` is created on the thread and never leaves it, so it
/// need not be `Send`.
pub struct Worker<S> {
    /// Held by the caller whose job is running. The others wait here, so a
    /// caller's limit covers its own job and never one queued before it.
    turn: Mutex<()>,
    /// The current thread's job queue, if one is running.
    jobs: Mutex<Option<Sender<Job<S>>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Locks `mutex`, or gives up after `limit`.
fn lock_within<T>(mutex: &Mutex<T>, limit: Duration) -> Option<MutexGuard<'_, T>> {
    let started = Instant::now();
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) if started.elapsed() >= limit => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

impl<S: Default + 'static> Worker<S> {
    pub const fn new() -> Self {
        Self { turn: Mutex::new(()), jobs: Mutex::new(None) }
    }

    /// Runs `job` on the thread, starting one if needed, and returns its result.
    /// Callers take turns: each waits at most `limit` for its turn, and then at
    /// most `limit` for its job.
    pub fn run<T: Send + 'static>(
        &self,
        limit: Duration,
        job: impl FnOnce(&mut S) -> T + Send + 'static,
    ) -> Result<T, WorkerStuck> {
        let _turn = lock_within(&self.turn, limit).ok_or(WorkerStuck)?;
        let (reply, answer) = channel();
        self.send(Box::new(move |s| {
            let _ = reply.send(job(s));
        }));
        answer.recv_timeout(limit).map_err(|_| {
            // Abandon the thread: nobody else can have replaced it during this
            // turn. If it ever gets free again, it finds its queue closed, drops
            // its state and ends.
            *lock(&self.jobs) = None;
            WorkerStuck
        })
    }

    /// Queues `job` without waiting for it. Does nothing when no thread runs,
    /// since there is then no state to work on. Meant for short jobs: the time
    /// one takes counts towards the limit of the next `run`.
    pub fn post(&self, job: impl FnOnce(&mut S) + Send + 'static) {
        if let Some(jobs) = &*lock(&self.jobs) {
            let _ = jobs.send(Box::new(job));
        }
    }

    /// Queues `job`, on a new thread if none is running.
    fn send(&self, mut job: Job<S>) {
        let mut current = lock(&self.jobs);
        if let Some(jobs) = &*current {
            match jobs.send(job) {
                Ok(()) => return,
                // The thread died (a job panicked): give the job to a new one.
                Err(returned) => job = returned.0,
            }
        }
        let (jobs, queue) = channel::<Job<S>>();
        std::thread::spawn(move || {
            let mut s = S::default();
            while let Ok(job) = queue.recv() {
                job(&mut s);
            }
        });
        let _ = jobs.send(job);
        *current = Some(jobs);
    }
}

/// Drops `value` on a thread of its own and waits up to `limit` for that.
/// Returns whether it finished; if not, the thread is left to it.
pub fn drop_within<T: Send + 'static>(value: T, limit: Duration) -> bool {
    let (done, finished) = channel();
    std::thread::spawn(move || {
        drop(value);
        let _ = done.send(());
    });
    finished.recv_timeout(limit).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(5);
    const SHORT: Duration = Duration::from_millis(50);

    #[test]
    fn jobs_share_the_state_of_one_thread() {
        let w = Worker::<u32>::new();
        for expected in 1..=3 {
            assert_eq!(w.run(LONG, |n| { *n += 1; *n }), Ok(expected));
        }
    }

    #[test]
    fn a_stuck_job_returns_in_time_and_the_next_gets_a_new_thread() {
        let w = Worker::<u32>::new();
        w.run(LONG, |n| *n = 7).unwrap();
        // Blocks until the test ends, like a call that never returns.
        let (_never, blocked) = channel::<()>();
        let started = Instant::now();
        assert_eq!(w.run(SHORT, move |_| { let _ = blocked.recv(); }), Err(WorkerStuck));
        assert!(started.elapsed() < LONG);
        assert_eq!(w.run(LONG, |n| *n), Ok(0), "the new thread starts with new state");
    }

    #[test]
    fn a_turn_that_does_not_come_ends_the_wait_and_leaves_the_running_job_alone() {
        let w = std::sync::Arc::new(Worker::<u32>::new());
        w.run(LONG, |n| *n = 7).unwrap();
        let w2 = w.clone();
        let (started, has_started) = channel();
        let (go_on, blocked) = channel::<()>();
        let first = std::thread::spawn(move || {
            w2.run(LONG, move |_| { let _ = started.send(()); let _ = blocked.recv(); })
        });
        has_started.recv().unwrap();
        assert_eq!(w.run(SHORT, |n| *n = 8), Err(WorkerStuck));
        go_on.send(()).unwrap();
        assert_eq!(first.join().unwrap(), Ok(()));
        assert_eq!(w.run(LONG, |n| *n), Ok(7), "same thread; the refused job never ran");
    }

    #[test]
    fn a_caller_behind_a_stuck_job_gets_its_own_time_on_a_new_thread() {
        let w = std::sync::Arc::new(Worker::<u32>::new());
        let (_never, blocked) = channel::<()>();
        let w2 = w.clone();
        let (started, has_started) = channel();
        let first = std::thread::spawn(move || {
            w2.run(SHORT * 2, move |_| { let _ = started.send(()); let _ = blocked.recv(); })
        });
        has_started.recv().unwrap();
        assert_eq!(w.run(SHORT * 10, |n| *n), Ok(0));
        assert_eq!(first.join().unwrap(), Err(WorkerStuck));
    }

    #[test]
    fn waiting_for_another_callers_job_does_not_use_up_the_limit() {
        let w = std::sync::Arc::new(Worker::<u32>::new());
        w.run(LONG, |n| *n = 7).unwrap();
        let w2 = w.clone();
        let (started, has_started) = channel();
        let first = std::thread::spawn(move || {
            w2.run(LONG, move |_| { let _ = started.send(()); std::thread::sleep(SHORT * 6); })
        });
        has_started.recv().unwrap();
        // Turn and job together take longer than the limit; each alone does not.
        let slow = |n: &mut u32| { std::thread::sleep(SHORT * 6); *n };
        assert_eq!(w.run(SHORT * 9, slow), Ok(7), "same thread, with its state");
        assert_eq!(first.join().unwrap(), Ok(()));
    }

    #[test]
    fn a_panicking_job_does_not_break_the_next() {
        let w = Worker::<u32>::new();
        assert_eq!(w.run(LONG, |_| -> u32 { panic!("expected in this test") }), Err(WorkerStuck));
        assert_eq!(w.run(LONG, |n| *n), Ok(0));
    }

    #[test]
    fn a_job_after_a_panicked_post_gets_a_new_thread() {
        let w = Worker::<u32>::new();
        w.run(LONG, |n| *n = 7).unwrap();
        w.post(|_| panic!("expected in this test"));
        // Nobody waits for a posted job, so give its thread time to end.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(w.run(LONG, |n| *n), Ok(0));
    }

    #[test]
    fn post_runs_only_on_an_existing_thread() {
        let w = Worker::<u32>::new();
        w.post(|n| *n = 1);
        assert_eq!(w.run(LONG, |n| *n), Ok(0));
        w.post(|n| *n = 2);
        assert_eq!(w.run(LONG, |n| *n), Ok(2));
    }

    #[test]
    fn a_drop_that_blocks_is_left_behind() {
        struct Blocks(std::sync::mpsc::Receiver<()>);
        impl Drop for Blocks {
            fn drop(&mut self) {
                let _ = self.0.recv();
            }
        }
        let (_never, blocked) = channel::<()>();
        assert!(!drop_within(Blocks(blocked), SHORT));
        assert!(drop_within(1u32, LONG));
    }
}
