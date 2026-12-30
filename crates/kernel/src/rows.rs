//! Hand each origin its final row. Scratch belongs to the worker.
//! The queue owns only the rows that have not yet started.
use crate::street::router::worker_threads;
use crate::{CancelToken, RouteError};
use std::sync::Mutex;

pub(crate) struct Rows<'a> {
    count: usize,
    requested: usize,
    cancel: &'a CancelToken,
}

impl<'a> Rows<'a> {
    pub(crate) fn new(count: usize, requested: usize, cancel: &'a CancelToken) -> Self {
        Self {
            count,
            requested,
            cancel,
        }
    }

    /// Write fixed-width rows into one buffer, including missing values.
    pub(crate) fn fill<S: Default, T: Clone + Send>(
        self,
        width: usize,
        empty: T,
        write: impl Fn(usize, &mut S, &mut [T]) -> Result<(), RouteError> + Sync,
    ) -> Result<Vec<T>, RouteError> {
        self.cancel.check()?;
        let cells = self.count.checked_mul(width).ok_or_else(too_large)?;
        self.collect(width, cells, |out, n| out.resize(n, empty.clone()), write)
    }

    /// Group individual points into work items without padding the last
    /// batch. The callback receives the index of the first point.
    pub(crate) fn batches<S: Default, T: Clone + Send>(
        self,
        width: std::num::NonZeroUsize,
        empty: T,
        write: impl Fn(usize, &mut S, &mut [T]) -> Result<(), RouteError> + Sync,
    ) -> Result<Vec<T>, RouteError> {
        let cells = self.count;
        let width = width.get();
        let batches = Self {
            count: cells.div_ceil(width),
            ..self
        };
        batches.collect(
            width,
            cells,
            |out, n| out.resize(n, empty.clone()),
            |index, scratch, batch| write(index * width, scratch, batch),
        )
    }

    /// One slot per origin for results whose lengths depend on the search.
    pub(crate) fn map<S: Default, T: Default + Send>(
        self,
        route: impl Fn(usize, &mut S) -> Result<T, RouteError> + Sync,
    ) -> Result<Vec<T>, RouteError> {
        let cells = self.count;
        self.collect(
            1,
            cells,
            |out, n| out.resize_with(n, T::default),
            |index, scratch, slot| {
                slot[0] = route(index, scratch)?;
                Ok(())
            },
        )
    }

    /// Distribute disjoint slices in input order. Release the queue lock
    /// before routing. Stop handing out rows after a failure. All earlier
    /// rows have already started, so joining them preserves the first error
    /// in input order. Cancellation discards the entire allocation.
    fn collect<S: Default, T: Send>(
        self,
        width: usize,
        cells: usize,
        mut initialize: impl FnMut(&mut Vec<T>, usize),
        write: impl Fn(usize, &mut S, &mut [T]) -> Result<(), RouteError> + Sync,
    ) -> Result<Vec<T>, RouteError> {
        let Self {
            count,
            requested,
            cancel,
        } = self;
        cancel.check()?;
        debug_assert!(width == 0 || count == cells.div_ceil(width));
        let mut result = Vec::new();
        result.try_reserve_exact(cells).map_err(|_| too_large())?;
        // Reserve once. Touch at most 64 KiB of ordinary cells between
        // checks, even when the first row spans the whole service area.
        let block = (64 * 1024 / size_of::<T>().max(1)).max(1);
        for start in (0..cells).step_by(block) {
            cancel.check()?;
            initialize(&mut result, cells.min(start.saturating_add(block)));
        }
        cancel.check()?;
        if count == 0 {
            return Ok(result);
        }
        let workers = worker_threads(requested, count);
        if workers == 1 || width == 0 {
            let mut scratch = S::default();
            for index in 0..count {
                cancel.check()?;
                let start = index * width;
                let end = start.saturating_add(width).min(cells);
                if let Err(error) = write(index, &mut scratch, &mut result[start..end]) {
                    cancel.check()?;
                    return Err(error);
                }
            }
        } else {
            let queue = Mutex::new(Some(result.chunks_mut(width).enumerate()));
            let failures = crate::sys::scoped(0..workers, |_| {
                let mut scratch = S::default();
                while !cancel.is_cancelled() {
                    let (index, row) =
                        queue.lock().expect("row queue poisoned").as_mut()?.next()?;
                    if let Err(error) = write(index, &mut scratch, row) {
                        *queue.lock().expect("row queue poisoned") = None;
                        return Some((index, error));
                    }
                }
                None
            });
            cancel.check()?;
            if let Some((_, error)) = failures
                .into_iter()
                .flatten()
                .min_by_key(|(index, _)| *index)
            {
                return Err(error);
            }
        }
        cancel.check()?;
        Ok(result)
    }
}

fn too_large() -> RouteError {
    RouteError::Invalid("routing result exceeds available memory".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn cancellation_interrupts_the_first_large_row_before_routing() {
        let cancel = CancelToken::new();
        let mut initialized = 0;
        let width = 2 * 1024 * 1024;
        let result = Rows::new(1, 4, &cancel).collect::<(), i32>(
            width,
            width,
            |values, next| {
                values.resize(next, i32::MAX);
                initialized = values.len();
                cancel.cancel();
            },
            |_, _, _| panic!("cancelled before routing"),
        );
        assert!(matches!(result, Err(RouteError::Cancelled)));
        assert_eq!(initialized * size_of::<i32>(), 64 * 1024);
    }

    #[test]
    fn disjoint_rows_preserve_order_and_initial_values_at_every_width() {
        for workers in [1, 2, 4] {
            let cancel = CancelToken::new();
            for (count, width) in [(0, 2), (7, 0), (1, 3), (1027, 23)] {
                let calls = AtomicUsize::new(0);
                let actual = Rows::new(count, workers, &cancel)
                    .fill::<(), _>(width, None, |index, _, row| {
                        calls.fetch_add(1, Ordering::Relaxed);
                        assert_eq!(row.len(), width);
                        if index % 7 != 0 {
                            row.fill(Some(index));
                        }
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(calls.load(Ordering::Relaxed), count);
                let expected = (0..count)
                    .flat_map(|i| std::iter::repeat_n((i % 7 != 0).then_some(i), width))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn variable_rows_keep_order_and_do_not_share_scratch() {
        for workers in [1, 2, 4] {
            let cancel = CancelToken::new();
            for count in [0, 1, 7, 1300] {
                let actual = Rows::new(count, workers, &cancel)
                    .map(|i, scratch: &mut Vec<usize>| {
                        scratch.clear();
                        scratch.extend(std::iter::repeat_n(i, i % 17));
                        Ok(scratch.clone())
                    })
                    .unwrap();
                assert_eq!(actual.len(), count);
                for (i, row) in actual.iter().enumerate() {
                    assert_eq!(*row, vec![i; i % 17]);
                }
            }
            let cancelled = Rows::new(65, workers, &cancel).map(|i, _: &mut ()| {
                if i == 64 {
                    cancel.cancel();
                }
                Ok(vec![i])
            });
            assert_eq!(cancelled, Err(RouteError::Cancelled));
            assert_eq!(
                Rows::new(0, workers, &cancel).map::<(), Vec<usize>>(|_, _| unreachable!()),
                Err(RouteError::Cancelled)
            );
        }
    }

    #[test]
    fn racing_failures_do_not_start_more_origins() {
        let cancel = CancelToken::new();
        let workers = 2;
        let calls = AtomicUsize::new(0);
        let failures = Rows::new(1024, workers, &cancel).map::<(), Vec<u32>>(|i, _| {
            assert!(i < 2);
            calls.fetch_add(1, Ordering::Relaxed);
            Err(RouteError::Invalid(i.to_string()))
        });
        assert!((1..=2).contains(&calls.load(Ordering::Relaxed)));
        assert_eq!(failures, Err(RouteError::Invalid("0".into())));
    }

    #[test]
    fn failures_are_ordered_and_cancellation_discards_completed_rows() {
        for workers in [1, 4] {
            let cancel = CancelToken::new();
            let earliest = Rows::new(30, workers, &cancel).fill::<(), _>(3, 0, |i, _, _| {
                if i == 2 || i == 10 {
                    return Err(RouteError::Invalid(i.to_string()));
                }
                Ok(())
            });
            assert_eq!(earliest, Err(RouteError::Invalid("2".into())));
            assert!(Rows::new(usize::MAX, workers, &cancel)
                .fill::<(), _>(2, 0u32, |_, _, _| unreachable!())
                .is_err());
            assert!(Rows::new(usize::MAX, workers, &cancel)
                .fill::<(), _>(1, 0u32, |_, _, _| unreachable!())
                .is_err());
            let cancelled = Rows::new(30, workers, &cancel).fill::<(), _>(3, 0, |i, _, row| {
                row.fill(1);
                if i == 29 {
                    cancel.cancel();
                }
                Ok(())
            });
            assert_eq!(cancelled, Err(RouteError::Cancelled));
            let cancel = CancelToken::new();
            let raced = Rows::new(1, workers, &cancel).fill::<(), _>(1, 0u32, |_, _, _| {
                cancel.cancel();
                Err(RouteError::Invalid("discarded".into()))
            });
            assert_eq!(raced, Err(RouteError::Cancelled));
            assert_eq!(
                Rows::new(1, workers, &cancel).fill::<(), _>(1, 0u32, |_, _, _| unreachable!()),
                Err(RouteError::Cancelled)
            );
        }
    }
}
