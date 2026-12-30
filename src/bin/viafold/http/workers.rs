//! Bound blocking work independently of the HTTP event loop.
//!
//! Every query already owns a worker permit, including the brief handoff
//! between publishing the last bytes and returning to the worker loop.
//! The pool starts threads lazily and can refuse a job before accepting it.
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;

#[cfg(test)]
mod tests;

type Job = Box<dyn FnOnce() + Send>;

enum Work {
    Query(Job),
    Refresh(Job),
}

pub(super) struct Workers {
    limit: usize,
    shared: Arc<Shared>,
}

/// Workers own only this state. Dropping the server wakes every idle
/// thread without waiting for a blocking file read during shutdown.
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    idle: Duration,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Job>,
    refresh: Option<Job>,
    threads: usize,
    running: usize,
    closed: bool,
}

impl State {
    fn pending(&self) -> usize {
        self.waiting.len() + usize::from(self.refresh.is_some())
    }

    fn next(&mut self) -> Option<Job> {
        self.waiting.pop_front().or_else(|| self.refresh.take())
    }
}

impl Workers {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit,
            shared: Arc::new(Shared {
                state: Mutex::default(),
                ready: Condvar::new(),
                idle: Duration::from_secs(10),
            }),
        }
    }

    pub(super) fn submit(&self, job: impl FnOnce() + Send + 'static) -> Result<(), Unavailable> {
        self.schedule(Work::Query(Box::new(job)), start)
    }

    /// Only one periodic pass can be outstanding. It cannot consume a
    /// request slot or displace an admitted query during a handoff.
    pub(super) fn refresh(&self, job: impl FnOnce() + Send + 'static) -> Result<(), Unavailable> {
        self.schedule(Work::Refresh(Box::new(job)), start)
    }

    fn schedule(
        &self,
        work: Work,
        spawn: impl FnOnce(Arc<Shared>) -> std::io::Result<()>,
    ) -> Result<(), Unavailable> {
        let mut state = self.shared.state.lock().unwrap();
        match &work {
            Work::Query(_) if state.waiting.len() >= self.limit => return Err(Unavailable),
            Work::Refresh(_) if state.refresh.is_some() => return Err(Unavailable),
            _ => {}
        }
        // Count assignments awaiting pickup as well as running jobs.
        // On refusal the new job is dropped without ever entering the queue.
        let reserved = state.running + state.pending();
        if reserved >= state.threads && state.threads < self.limit {
            spawn(Arc::clone(&self.shared)).map_err(|_| Unavailable)?;
            state.threads += 1;
        }
        match work {
            Work::Query(job) => state.waiting.push_back(job),
            Work::Refresh(job) => state.refresh = Some(job),
        }
        drop(state);
        self.shared.ready.notify_one();
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct Unavailable;

fn start(shared: Arc<Shared>) -> std::io::Result<()> {
    // Response writers use this runtime to wait for output capacity.
    let handle = Handle::current();
    std::thread::Builder::new().spawn(move || {
        let _entered = handle.enter();
        shared.run();
    })?;
    Ok(())
}

impl Shared {
    fn run(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            let (mut ready, _) = self
                .ready
                .wait_timeout_while(state, self.idle, |s| s.pending() == 0 && !s.closed)
                .unwrap();
            let Some(job) = ready.next() else {
                // Timeout and submission use the same lock. No sender can
                // count this thread as idle once it has decided to exit.
                ready.threads -= 1;
                return;
            };
            ready.running += 1;
            drop(ready);
            // Each job owns its input, permit and reply channel. A panic
            // closes the channel and cannot poison the scheduler lock.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            state = self.state.lock().unwrap();
            state.running -= 1;
        }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().closed = true;
        self.shared.ready.notify_all();
    }
}
