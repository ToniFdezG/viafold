// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Reproducible service-clock draws for fare matrices and paired journeys.
//! The origin seeds the clock sequence independently of headway offsets.
use crate::jcompat::{double_hash, objects_hash, MersenneTwister};
use crate::{CancelToken, RouteError};
use std::ops::Range;

pub(crate) fn check(duration: i32, draws: i32) -> Result<i32, RouteError> {
    if draws == 200 {
        return Err(RouteError::Invalid(
            "the multi-criteria router does not accept exactly 200 Monte Carlo draws; \
             use a slightly different time window or number of draws per minute"
                .into(),
        ));
    }
    if draws <= 0 {
        return Err(RouteError::Invalid(
            "the multi-criteria router needs at least one Monte Carlo draw".into(),
        ));
    }
    let mean = duration / draws;
    if mean < 2 {
        return Err(RouteError::Invalid(format!(
            "the multi-criteria router cannot sample {draws} departure times in a window of {duration} s; \
             use fewer draws per minute"
        )));
    }
    Ok(mean)
}

/// The caller validates the service interval and draw count before routing.
/// Keep consuming the same random stream even on oversampled attempts.
pub(crate) fn departures(
    (lat, lon): (f64, f64),
    seed: Option<i32>,
    window: Range<i32>,
    draws: i32,
    cancel: &CancelToken,
) -> Result<Vec<i32>, RouteError> {
    let mean = check(window.end - window.start, draws)?;
    let count = draws as usize;
    let hash = match seed {
        None => objects_hash(&[double_hash(lat), double_hash(lon)]),
        Some(s) => objects_hash(&[s, double_hash(lat), double_hash(lon), 1]),
    };
    let mut random = MersenneTwister::from_long(i64::from(hash));
    let mut times = Vec::new();
    cancel.check()?;
    times
        .try_reserve_exact(count)
        .map_err(|_| RouteError::Invalid("departure sample is too large to allocate".into()))?;
    for _ in 0..1_000_000 {
        cancel.check()?;
        times.clear();
        let mut t = window.start + random.next_int(mean);
        let mut n = 0usize;
        while t < window.end {
            if n < count {
                times.push(t);
            }
            n += 1;
            if n.is_multiple_of(1024) {
                cancel.check()?;
            }
            t = t
                .saturating_add(random.next_int(mean))
                .saturating_add(mean / 2);
        }
        if n == count {
            return Ok(times);
        }
    }
    Err(RouteError::Invalid(format!(
        "the multi-criteria router cannot sample exactly {draws} departure times in this \
         window; use fewer draws per minute"
    )))
}
