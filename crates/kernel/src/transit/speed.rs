//! Per-graph cache for transfers involving a fixed or rounded station time.
//! Keep the current table readable while a single replacement is prepared.
use super::walk::TransferRows;
use crate::{shared::Shared, CancelToken, RouteError};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Default, Debug)]
pub(super) struct SpeedCache {
    state: Mutex<State>,
    available: Condvar,
}

#[derive(Default, Debug)]
struct State {
    ready: Option<(i32, Shared<TransferRows>)>,
    building: bool,
}

/// Always release the build slot, including on early return and unwind.
struct Builder<'a>(&'a SpeedCache);
impl Drop for Builder<'_> {
    fn drop(&mut self) {
        self.0.lock().building = false;
        self.0.available.notify_all();
    }
}

impl SpeedCache {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn get(
        &self,
        speed: i32,
        cancel: &CancelToken,
        compute: impl FnOnce() -> Result<TransferRows, RouteError>,
    ) -> Result<Shared<TransferRows>, RouteError> {
        let mut state = self.lock();
        loop {
            cancel.check()?;
            if let Some((_, rows)) = state.ready.as_ref().filter(|(s, _)| *s == speed) {
                return Ok(rows.clone());
            }
            if !state.building {
                break;
            }
            // A token can change without a notification from this cache.
            // Wake periodically even if the current builder has a long row.
            (state, _) = self
                .available
                .wait_timeout(state, Duration::from_millis(5))
                .unwrap_or_else(|e| e.into_inner());
        }
        state.building = true;
        drop(state);
        let _builder = Builder(self);
        let rows: Shared<_> = compute()?.into();
        cancel.check()?;
        // Never hold the mutex while searching or dropping old rows.
        let old = self.lock().ready.replace((speed, rows.clone()));
        drop(old);
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Instant};

    fn sample(value: i32) -> Result<TransferRows, RouteError> {
        Ok(vec![vec![(0, value)]])
    }

    #[test]
    fn cancelled_work_cannot_replace_the_last_complete_table() {
        let cache = SpeedCache::default();
        let fresh = CancelToken::new();
        let current = cache.get(1200, &fresh, || sample(1)).unwrap();
        let stop = CancelToken::new();
        assert_eq!(
            cache
                .get(1300, &stop, || {
                    stop.cancel();
                    sample(2)
                })
                .unwrap_err(),
            RouteError::Cancelled
        );
        assert_eq!(cache.get(1200, &fresh, || panic!()).unwrap(), current);
        assert_eq!(cache.get(1300, &fresh, || sample(3)).unwrap()[0], [(0, 3)]);
        assert_eq!(current[0], [(0, 1)]);
        assert_eq!(
            cache.get(1300, &stop, || panic!()).unwrap_err(),
            RouteError::Cancelled
        );
    }

    #[test]
    fn waiting_has_its_own_deadline_and_cached_reads_do_not_queue() {
        let cache = SpeedCache::default();
        let fresh = CancelToken::new();
        cache.get(1200, &fresh, || sample(1)).unwrap();
        std::thread::scope(|scope| {
            let (started, waiting) = channel();
            let (resume, go) = channel();
            let shared = &cache;
            let worker = scope.spawn(move || {
                shared.get(1300, &CancelToken::new(), || {
                    started.send(()).unwrap();
                    go.recv_timeout(Duration::from_secs(5)).unwrap();
                    sample(2)
                })
            });
            waiting.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(cache.get(1200, &fresh, || panic!()).unwrap()[0], [(0, 1)]);
            let token = CancelToken::with_deadline(Instant::now() + Duration::from_millis(15));
            assert_eq!(
                cache.get(1300, &token, || panic!()).unwrap_err(),
                RouteError::Cancelled
            );
            resume.send(()).unwrap();
            assert_eq!(worker.join().unwrap().unwrap()[0], [(0, 2)]);
            assert_eq!(cache.get(1300, &fresh, || panic!()).unwrap()[0], [(0, 2)]);
        });
    }

    #[test]
    fn concurrent_misses_for_one_speed_compute_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cache = SpeedCache::default();
        let calls = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let result = cache
                        .get(1200, &CancelToken::new(), || {
                            calls.fetch_add(1, Ordering::SeqCst);
                            sample(9)
                        })
                        .unwrap();
                    assert_eq!(result[0], [(0, 9)]);
                });
            }
        });
        assert_eq!(calls.into_inner(), 1);
    }
}
