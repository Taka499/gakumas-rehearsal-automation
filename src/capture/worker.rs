//! A thread that owns some state and runs jobs on it one at a time, for callers
//! that must never wait forever (#41): on Windows 10 a screen-capture call has
//! been seen to block and never return. A job that takes too long gives its
//! caller [`WorkerStuck`], and the thread is abandoned with its state; the next
//! job starts a new thread. Nothing here knows about capturing, so it is
//! unit-tested without a window.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

/// The job did not finish within its limit (or its thread died).
#[derive(Debug, PartialEq, Eq)]
pub struct WorkerStuck;

/// The running thread's job queue, and which thread it is.
struct Running<S> {
    generation: u64,
    jobs: Sender<Job<S>>,
}

/// See the module text. `S` is created on the thread and never leaves it, so it
/// need not be `Send`.
pub struct Worker<S> {
    /// The current thread (if any) and the generation of the next one.
    state: Mutex<(Option<Running<S>>, u64)>,
}

impl<S: Default + 'static> Worker<S> {
    pub const fn new() -> Self {
        Self { state: Mutex::new((None, 0)) }
    }

    fn lock(&self) -> MutexGuard<'_, (Option<Running<S>>, u64)> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `job` on the thread, starting one if needed, and returns its result.
    /// `limit` includes the time spent waiting for jobs queued before it.
    pub fn run<T: Send + 'static>(
        &self,
        limit: Duration,
        job: impl FnOnce(&mut S) -> T + Send + 'static,
    ) -> Result<T, WorkerStuck> {
        let (reply, answer) = channel();
        let generation = self.send(Box::new(move |s| {
            let _ = reply.send(job(s));
        }));
        answer.recv_timeout(limit).map_err(|_| {
            // Abandon this thread, unless another caller already has. If it ever
            // gets free again, it finds its queue closed, drops its state and ends.
            let mut state = self.lock();
            if state.0.as_ref().is_some_and(|r| r.generation == generation) {
                state.0 = None;
            }
            WorkerStuck
        })
    }

    /// Queues `job` without waiting for it. Does nothing when no thread runs,
    /// since there is then no state to work on.
    pub fn post(&self, job: impl FnOnce(&mut S) + Send + 'static) {
        if let Some(running) = &self.lock().0 {
            let _ = running.jobs.send(Box::new(job));
        }
    }

    /// Queues `job`, on a new thread if none is running, and returns the
    /// thread's generation.
    fn send(&self, mut job: Job<S>) -> u64 {
        let mut state = self.lock();
        if let Some(running) = &state.0 {
            match running.jobs.send(job) {
                Ok(()) => return running.generation,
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
        let generation = state.1;
        *state = (Some(Running { generation, jobs }), generation + 1);
        generation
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
    use std::time::Instant;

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
    fn a_late_timeout_does_not_abandon_the_new_thread() {
        let w = std::sync::Arc::new(Worker::<u32>::new());
        let (_never, blocked) = channel::<()>();
        let w2 = w.clone();
        let (started, has_started) = channel();
        let first = std::thread::spawn(move || {
            w2.run(SHORT, move |_| { let _ = started.send(()); let _ = blocked.recv(); })
        });
        has_started.recv().unwrap();
        // Queued behind the stuck job, and times out after it.
        let w3 = w.clone();
        let second = std::thread::spawn(move || w3.run(SHORT * 6, |n| *n));
        assert_eq!(first.join().unwrap(), Err(WorkerStuck));
        w.run(LONG, |n| *n = 7).unwrap();
        assert_eq!(second.join().unwrap(), Err(WorkerStuck));
        assert_eq!(w.run(LONG, |n| *n), Ok(7), "the new thread and its state survive");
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
