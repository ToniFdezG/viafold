//! Share one cold load, including its failure, with concurrent callers.
//! A dropped loader wakes its followers even during unwinding.
use super::memory::Charge;
use super::{Directory, Failure, Key, Outcome};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Flight {
    result: Mutex<Option<Outcome>>,
    ready: Condvar,
}

impl Flight {
    pub(super) fn wait(&self, closed: impl Fn() -> bool) -> Outcome {
        let mut result = self.result.lock().map_err(|_| Failure::Unavailable)?;
        loop {
            if closed() {
                return Err(Failure::Closed);
            }
            if let Some(done) = &*result {
                return done.clone();
            }
            result = self
                .ready
                .wait_timeout(result, Duration::from_millis(5))
                .map_err(|_| Failure::Unavailable)?
                .0;
        }
    }

    fn complete(&self, outcome: Outcome) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
        self.ready.notify_all();
    }
}

pub(super) struct Loader<'a> {
    directory: &'a Directory,
    key: Key,
    flight: Arc<Flight>,
    finished: bool,
}

impl<'a> Loader<'a> {
    pub(super) fn start(directory: &'a Directory, key: Key, flight: Arc<Flight>) -> Self {
        Self {
            directory,
            key,
            flight,
            finished: false,
        }
    }

    pub(super) fn run(mut self, charge: Charge) -> Outcome {
        let result = self.directory.load(self.key, charge);
        self.publish(result)
    }

    fn publish(&mut self, result: Outcome) -> Outcome {
        let outcome = self.directory.complete(self.key, result);
        self.finished = true;
        self.flight.complete(outcome.clone());
        outcome
    }
}

impl Drop for Loader<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.publish(Err(Failure::Unavailable));
        }
    }
}
