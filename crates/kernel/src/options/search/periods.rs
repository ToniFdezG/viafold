//! Coarse time bounds over the active frequency templates of one pattern.
//! No changes to the timetable order used by matrix sampling or tie breaks.
use crate::transit::layer::Pattern;

// One span per 64 bytes of u32 trip IDs. The index adds at most one pair
// of clocks to a partial block. A single block needs no partition search.
const BLOCK: usize = 64 / size_of::<u32>();

#[derive(Clone, Debug)]
struct Span {
    opens: i32,
    through: i32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Periods(Box<[Span]>);

impl Periods {
    pub(super) fn new(pattern: &Pattern, ids: &mut [u32], equal_stops: bool) -> Self {
        if ids.len() <= BLOCK || pattern.stops.is_empty() {
            return Self::default();
        }
        let last = pattern.stops.len() - 1;
        let first = |&id: &u32| {
            let t = &pattern.trips[id as usize];
            let start = t
                .frequencies
                .iter()
                .map(|f| f.start)
                .min()
                .expect("frequency trip");
            (start.saturating_add(t.clock(0, true, equal_stops)), id)
        };
        // Clock offsets at the first and last stops bound every boarding
        // only after the graph has proved nondecreasing dwell and travel.
        // The general scan sorts candidates by actual time and original ID.
        ids.sort_unstable_by_key(first);
        let mut through = i32::MIN;
        let spans = ids
            .chunks(BLOCK)
            .map(|ids| {
                for &id in ids {
                    let t = &pattern.trips[id as usize];
                    let end = t
                        .frequencies
                        .iter()
                        .map(|f| f.end)
                        .max()
                        .expect("frequency trip");
                    through = through.max(end.saturating_add(t.clock(last, true, equal_stops)));
                }
                Span {
                    opens: first(&ids[0]).0,
                    through,
                }
            })
            .collect();
        Self(spans)
    }

    pub(super) fn payload(&self) -> usize {
        size_of_val(&*self.0)
    }

    /// Retain all periods that might produce a boarding in [ready, horizon).
    /// `through` is a prefix maximum. An overlapping period can keep extra
    /// blocks in the scan, but cannot conceal another viable departure.
    #[inline]
    pub(super) fn candidates<'a>(&self, ids: &'a [u32], ready: i32, horizon: i32) -> &'a [u32] {
        if self.0.is_empty() {
            return ids;
        }
        if ready >= horizon {
            return &[];
        }
        let hi = self.0.partition_point(|b| b.opens < horizon);
        let lo = self.0[..hi].partition_point(|b| b.through < ready);
        let length = ids.len();
        &ids[(lo * BLOCK).min(length)..(hi * BLOCK).min(length)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transit::layer::FrequencyEntry;
    use crate::{build_from_bytes, BuildOptions};

    fn pattern() -> Pattern {
        let network = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "service.zip",
                include_bytes!("../../../../../tests/fixtures/headways.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let mut p = network
            .transit_parts()
            .unwrap()
            .0
            .patterns
            .iter()
            .find(|p| p.has_frequencies)
            .unwrap()
            .clone();
        let seed = p.trips.iter().find(|t| t.is_frequency()).unwrap().clone();
        p.trips.clear();
        // Non-monotone input order, a partial last block, one very long
        // overlap and separate intervals. The first service starts before
        // midnight on the previous date. The last starts after midnight.
        let count = 4 * BLOCK + 3;
        for i in 0..count {
            let mut t = seed.clone();
            let slot = (i * (count - 1)) % count;
            let start = (slot as i32 - 7) * 1800;
            let f = FrequencyEntry {
                start,
                end: start + 75,
                headway: 15,
                exact: i % 2 == 0,
            };
            t.frequencies = vec![
                FrequencyEntry {
                    start: start + 300,
                    end: start + 360,
                    ..f
                },
                f,
            ];
            if slot == 1 {
                t.frequencies[0].end = 65_536;
            }
            p.trips.push(t);
        }
        p
    }

    #[test]
    fn short_patterns_use_the_original_slice_without_extra_storage() {
        let pat = pattern();
        for n in [0, 1, BLOCK] {
            let mut ids = (0..n as u32).collect::<Vec<_>>();
            let orig = ids.clone();
            let periods = Periods::new(&pat, &mut ids, false);
            assert_eq!(periods.payload(), 0);
            assert_eq!(periods.candidates(&ids, 0, 60), &orig);
        }
    }

    #[test]
    fn spans_only_skip_blocks_disjoint_from_the_boarding_window() {
        let pat = pattern();
        for equal in [true, false] {
            let mut ids = (0..pat.trips.len() as u32).collect::<Vec<_>>();
            let periods = Periods::new(&pat, &mut ids, equal);
            assert_eq!(
                periods.payload(),
                ids.len().div_ceil(BLOCK) * size_of::<Span>()
            );
            assert!(periods.candidates(&ids, i32::MIN, -20_000).is_empty());
            assert!(periods.candidates(&ids, 180_000, i32::MAX).is_empty());
            assert!(periods.candidates(&ids, 300, 300).is_empty());
            assert!(periods.candidates(&ids, 16_000, 20_000).len() < ids.len());
            assert!(periods.candidates(&ids, 76_000, 87_000).len() < ids.len());

            for &id in &ids {
                let t = &pat.trips[id as usize];
                for pos in 0..pat.stops.len() {
                    let offset = t.clock(pos, true, equal);
                    for f in &t.frequencies {
                        for instant in [f.start + offset, f.end + offset] {
                            // Include the first second, and the final one that
                            // the default half-headway model could still use.
                            let range = periods.candidates(&ids, instant, instant + 1);
                            assert!(range.contains(&id));
                        }
                    }
                }
            }
        }
    }
}
