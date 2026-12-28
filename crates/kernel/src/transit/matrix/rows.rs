//! Fixed-width analytical rows go straight into one result allocation.
use super::{worker_threads, Scratch, TransitParams};
use crate::RouteError;
use std::sync::Mutex;

/// Distribute disjoint slices in input order. Release the queue lock
/// before routing. Workers can complete in any order, but the first
/// failing input row wins. Cancellation discards the entire allocation.
pub(crate) fn fill<T: Clone + Send>(
    params: &TransitParams,
    count: usize,
    width: usize,
    empty: T,
    write: impl Fn(usize, &mut Scratch, &mut [T]) -> Result<(), RouteError> + Sync,
) -> Result<Vec<T>, RouteError> {
    let cancel = &params.cancel;
    cancel.check()?;
    let too_large = || RouteError::Invalid("matrix result exceeds available memory".into());
    let cells = count.checked_mul(width).ok_or_else(too_large)?;
    let mut result = Vec::new();
    result.try_reserve_exact(cells).map_err(|_| too_large())?;
    result.resize(cells, empty);
    let workers = worker_threads(params.n_threads, count);
    if workers == 1 || width == 0 {
        let mut scratch = Scratch::default();
        for index in 0..count {
            cancel.check()?;
            let start = index * width;
            if let Err(error) = write(index, &mut scratch, &mut result[start..start + width]) {
                cancel.check()?;
                return Err(error);
            }
        }
    } else {
        let queue = Mutex::new(result.chunks_exact_mut(width).enumerate());
        let failures = crate::sys::scoped(0..workers, |_| {
            let mut scratch = Scratch::default();
            while !cancel.is_cancelled() {
                let (index, row) = queue.lock().expect("row queue poisoned").next()?;
                if let Err(error) = write(index, &mut scratch, row) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn disjoint_rows_preserve_order_and_initial_values_at_every_width() {
        for workers in [1, 2, 4] {
            let params = TransitParams {
                n_threads: workers,
                ..Default::default()
            };
            for (count, width) in [(0, 2), (7, 0), (1, 3), (1027, 23)] {
                let calls = AtomicUsize::new(0);
                let actual = fill(&params, count, width, None, |index, _, row| {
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
    fn failures_are_ordered_and_cancellation_discards_completed_rows() {
        for workers in [1, 4] {
            let mut p = TransitParams {
                n_threads: workers,
                ..Default::default()
            };
            let earliest = fill(&p, 30, 3, 0, |i, _, _| {
                if i == 2 || i == 10 {
                    return Err(RouteError::Invalid(i.to_string()));
                }
                Ok(())
            });
            assert_eq!(earliest, Err(RouteError::Invalid("2".into())));
            assert!(fill(&p, usize::MAX, 2, 0u32, |_, _, _| unreachable!()).is_err());
            assert!(fill(&p, usize::MAX, 1, 0u32, |_, _, _| unreachable!()).is_err());
            let cancelled = fill(&p, 30, 3, 0, |i, _, row| {
                row.fill(1);
                if i == 29 {
                    p.cancel.cancel();
                }
                Ok(())
            });
            assert_eq!(cancelled, Err(RouteError::Cancelled));
            p.cancel = crate::CancelToken::new();
            let raced = fill(&p, 1, 1, 0u32, |_, _, _| {
                p.cancel.cancel();
                Err(RouteError::Invalid("discarded".into()))
            });
            assert_eq!(raced, Err(RouteError::Cancelled));
            assert_eq!(
                fill(&p, 1, 1, 0u32, |_, _, _| unreachable!()),
                Err(RouteError::Cancelled)
            );
        }
    }
}
