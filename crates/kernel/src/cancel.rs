// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Cancelling a long computation from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// A flag that stops a running computation. Every routing parameter
/// struct carries one ([`RouteParams::cancel`](crate::RouteParams::cancel),
/// [`TransitParams::cancel`](crate::TransitParams::cancel)); keep
/// a clone, hand the parameters to the call, and call
/// [`cancel`](CancelToken::cancel) from any thread. The workers notice
/// between origins (between batches of eight in a street matrix computed
/// by contraction hierarchy, and between the rounds of the contraction)
/// and while preparing the output rows. Street point searches check
/// every 1,024 destination links during reduction. Walking access to
/// transit checks after each group of 1,024 street edges, stops or
/// destination splits. Transit searches also check at
/// each departure minute and Monte Carlo draw. Transit matrices check
/// between destinations and after the last one, including direct paths.
/// Transit surfaces also check between cells during output. A single
/// destination or a walk from one stop can finish before the next check.
/// Before boarding, the matrix also checks during timetable selection,
/// including frequency draw planning and through service matching.
/// Matrix and passenger searches check during fare validation, rule
/// conversion and bound preparation. A sort of sparse rules may finish
/// before the next check. The fare router also checks during a round,
/// including scheduled trips, frequency periods and transfer destinations.
/// The call then returns [`RouteError::Cancelled`]. The check is one
/// relaxed atomic load unless the caller also sets a monotonic deadline.
///
/// Clones share the flag. Once cancelled, a token stays cancelled: every
/// later call made with it returns `Cancelled` without routing a single
/// origin, so make a new one (the default) for the next call. Station
/// transfer preparation checks between stops and while waiting for a
/// different speed. Other setup such as validation and a single street
/// lookup can finish before the next check.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
    deadline: Option<Instant>,
}

impl CancelToken {
    /// A token that has not been cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also stop at or after a monotonic deadline. This is a cooperative
    /// limit on computation. It does not interrupt a blocking read or write.
    pub fn with_deadline(deadline: Instant) -> Self {
        Self {
            deadline: Some(deadline),
            ..Self::default()
        }
    }

    /// Ask the computations that hold this token to stop.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether [`cancel`](CancelToken::cancel) was called on this token or
    /// a clone of it, or the shared deadline has passed.
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed) || self.deadline.is_some_and(|d| Instant::now() >= d)
    }

    /// Check at the start of each block, including index zero.
    #[inline]
    pub(crate) fn check_every(&self, index: usize, interval: usize) -> Result<(), RouteError> {
        if index.is_multiple_of(interval) {
            self.check()?;
        }
        Ok(())
    }

    /// `Err(Cancelled)` once cancelled.
    pub fn check(&self) -> Result<(), RouteError> {
        if self.is_cancelled() {
            Err(RouteError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Why a routing computation returned no result.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteError {
    /// The parameters or the inputs were rejected; the message says why.
    Invalid(String),
    /// The call's [`CancelToken`] was cancelled before it finished.
    Cancelled,
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RouteError::Invalid(msg) => f.write_str(msg),
            RouteError::Cancelled => f.write_str("the computation was cancelled"),
        }
    }
}

impl std::error::Error for RouteError {}
