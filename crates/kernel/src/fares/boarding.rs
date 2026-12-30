// Boarding rules adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! One charge per boarding for the passenger and matrix searches.
use super::FareCalculator;

/// What the next boarding needs. Store the amount before the cap so a
/// later discount can still reduce the bill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FareState {
    pub(crate) paid: i32,
    /// Previous pattern, or -1 before the first ride.
    pub(crate) last: i32,
    /// An unlimited transfer leaves the discount clock running.
    pub(crate) prev_board: i32,
    pub(crate) discounts: i32,
}

impl Default for FareState {
    fn default() -> Self {
        Self {
            paid: 0,
            last: -1,
            prev_board: 0,
            discounts: 0,
        }
    }
}

/// The matrix additionally needs the latest boarding for the allowance
/// comparison. R5 starts that clock at -1 until the second boarding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FareProgress {
    state: FareState,
    current_board: i32,
}

impl Default for FareProgress {
    fn default() -> Self {
        Self {
            state: FareState::default(),
            current_board: -1,
        }
    }
}

/// Paid cents and the three values used to compare transfer allowances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FareBounds {
    pub(crate) paid: i32,
    pub(crate) value: i32,
    pub(crate) number: i32,
    pub(crate) expiration: i32,
}

impl FareCalculator {
    /// Match the signed arithmetic of the original fare calculator.
    pub(crate) fn board(&self, state: &FareState, pattern: i32, time: i32) -> FareState {
        let mut next = FareState {
            last: pattern,
            ..*state
        };
        if state.last >= 0 {
            let from = self.type_of(state.last);
            let to = self.type_of(pattern);
            if from == to && self.types[from as usize].unlimited {
                return next;
            }
            if state.discounts < self.max_discounted
                && time.wrapping_sub(state.prev_board) <= self.allowance_s
                && self.transfer_allowed(state.last, pattern)
            {
                if let Some(price) = self.transfers.price(from, to) {
                    let change = price.wrapping_sub(self.full(state.last));
                    next.paid = state.paid.wrapping_add(change);
                    next.discounts += 1;
                    next.prev_board = time;
                    return next;
                }
            }
        }
        next.paid = state.paid.wrapping_add(self.full(pattern));
        next.prev_board = time;
        next
    }

    pub(crate) fn total(&self, state: &FareState) -> i32 {
        if self.cap_positive {
            state.paid.min(self.cap)
        } else {
            state.paid
        }
    }

    pub(crate) fn ride(&self, previous: &FareProgress, pattern: i32, time: i32) -> FareProgress {
        FareProgress {
            state: self.board(&previous.state, pattern, time),
            current_board: if previous.state.last < 0 { -1 } else { time },
        }
    }

    pub(crate) fn bounds(&self, progress: &FareProgress) -> FareBounds {
        let state = &progress.state;
        let paid = self.total(state);
        let number = self.max_discounted.wrapping_sub(state.discounts);
        if state.last < 0 || number <= 0 {
            return FareBounds {
                paid,
                number: 0,
                value: 0,
                expiration: 0,
            };
        }
        FareBounds {
            paid,
            value: self.max_allowance[self.type_of(state.last) as usize],
            number,
            expiration: progress.current_board.wrapping_add(self.allowance_s),
        }
    }

    /// Replay only actual boardings, in travel order.
    pub(crate) fn fare(&self, rides: impl IntoIterator<Item = (i32, i32)>) -> FareBounds {
        let progress = rides
            .into_iter()
            .fold(FareProgress::default(), |p, (pattern, time)| {
                self.ride(&p, pattern, time)
            });
        self.bounds(&progress)
    }
}
