// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! A deterministic boarding clock shared by the FIFO and general pattern scans.
//! A deadline search inverts the same forward clock. No sampled matrix uses it.
use crate::transit::layer::FrequencyEntry;

/// The legacy expected-path query has already applied its boarding margin.
pub(crate) fn frequency_board(f: &FrequencyEntry, tt: i32, earliest: i32) -> Option<i32> {
    Boarding::new(earliest, earliest, false).at(f, tt)
}

/// The scheduled threshold is exclusive. With zero slack it can be one
/// second before the passenger gets there. Never start a wait before arrival.
#[derive(Clone, Copy)]
pub(super) struct Boarding {
    threshold: i32,
    reached: i32,
    full_headway: bool,
}

impl Boarding {
    pub(super) fn new(threshold: i32, reached: i32, full_headway: bool) -> Self {
        Self {
            threshold,
            reached,
            full_headway,
        }
    }

    /// Take the earliest usable period. A published clock wins a tie.
    #[inline]
    pub(super) fn first(self, entries: &[FrequencyEntry], tt: i32) -> Option<(i32, bool)> {
        entries
            .iter()
            .filter_map(|f| self.at(f, tt).map(|time| (time, !f.exact)))
            .min()
    }

    /// Shift both period limits by the departure offset at this stop.
    /// Use wide intermediates even if a malformed period lies outside i32.
    #[inline]
    pub(super) fn at(self, f: &FrequencyEntry, tt: i32) -> Option<i32> {
        let missing = crate::gtfs::jparse::INT_MISSING;
        if f.start == missing || f.end == missing || f.headway <= 0 {
            return None;
        }
        let start = i64::from(f.start) + i64::from(tt);
        let end = i64::from(f.end) + i64::from(tt);
        let h = i64::from(f.headway);
        let threshold = i64::from(self.threshold);
        let reached = i64::from(self.reached);
        let time = if f.exact {
            let k = if threshold < start {
                0
            } else {
                (threshold - start) / h + 1
            };
            start + k * h
        } else if self.full_headway {
            // Reserve a full interval after readiness. A passenger already
            // waiting before service starts can catch the first departure.
            start.max((threshold + 1).max(reached) + h)
        } else {
            // Preserve the expected-path convention, including its endpoint.
            let expected = threshold.max(reached).max(start) + h / 2;
            if expected > end {
                return None;
            }
            return i32::try_from(expected).ok();
        };
        if time >= end {
            return None;
        }
        i32::try_from(time).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: FrequencyEntry = FrequencyEntry {
        start: 100,
        end: 172,
        headway: 15,
        exact: false,
    };

    #[test]
    fn exact_clocks_match_enumeration_and_win_ties() {
        let exact = FrequencyEntry {
            exact: true,
            ..ENTRY
        };
        for threshold in 0..250 {
            let published = (100..172)
                .step_by(15)
                .map(|t| t + 21)
                .find(|&t| t > threshold);
            for full in [false, true] {
                let b = Boarding::new(threshold, threshold + 1, full);
                assert_eq!(b.at(&exact, 21), published);
            }
        }
        let b = Boarding::new(99, 100, true);
        let exact = FrequencyEntry {
            start: 115,
            ..exact
        };
        for periods in [[exact, ENTRY], [ENTRY, exact]] {
            assert_eq!(b.first(&periods, 21), Some((121, true)));
            assert_eq!(b.first(&periods, 0), Some((115, false)));
        }
    }

    #[test]
    fn full_wait_is_monotone_across_frequency_changes_and_service_gaps() {
        let entries = [
            FrequencyEntry {
                start: 195,
                end: 230,
                headway: 23,
                ..ENTRY
            },
            ENTRY,
        ];
        let mut previous = None;
        for ready in 0..240 {
            let board = Boarding::new(ready - 1, ready, true).first(&entries, 10);
            let expected = (110..182)
                .find(|&t| t - ready >= 15)
                .or_else(|| (205..240).find(|&t| t - ready >= 23));
            assert_eq!(board, expected.map(|time| (time, true)));
            assert!(previous <= Some(expected.unwrap_or(i32::MAX)));
            previous = Some(expected.unwrap_or(i32::MAX));
        }
    }

    #[test]
    fn half_wait_keeps_legacy_rounding_and_invalid_times_do_not_wrap() {
        assert_eq!(frequency_board(&ENTRY, 0, 165), Some(172));
        assert_eq!(frequency_board(&ENTRY, 0, 166), None);
        for full in [false, true] {
            let b = Boarding::new(0, 0, full);
            assert_eq!(b.at(&ENTRY, i32::MAX), None);
            for invalid in [
                FrequencyEntry {
                    start: crate::gtfs::jparse::INT_MISSING,
                    ..ENTRY
                },
                FrequencyEntry {
                    headway: 0,
                    ..ENTRY
                },
                FrequencyEntry {
                    headway: -1,
                    ..ENTRY
                },
            ] {
                assert_eq!(b.at(&invalid, 0), None);
            }
        }
    }
}
