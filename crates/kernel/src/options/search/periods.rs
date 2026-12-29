//! Coarse time bounds over the active frequency templates of one pattern.
//! No changes to the timetable order used by matrix sampling or tie breaks.
use crate::transit::layer::Pattern;

// One span per 64 bytes of u32 trip IDs. The index adds at most one pair
// of clocks to a partial block. A single block needs no partition search.
const BLOCK: usize = 64 / size_of::<u32>();

#[derive(Clone, Debug)]
struct Span {
    opens: i16,
    through: i16,
}

// An eight-second bucket spans the three adjacent service dates in a
// signed word. Negative seconds round down. The two outer buckets are
// unbounded: clipping can include an extra block but cannot exclude one.
#[inline]
fn bucket(second: i32) -> i16 {
    (second >> 3).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

#[derive(Clone, Debug, Default)]
pub(super) struct Periods(Box<[Span]>);

impl Periods {
    pub(super) fn new(pattern: &Pattern, ids: &mut [u32], equal_stops: bool) -> Self {
        if ids.len() <= BLOCK || pattern.stops.is_empty() {
            return Self::default();
        }
        let last = pattern.stops.len() - 1;
        let order = |&id: &u32| {
            let t = &pattern.trips[id as usize];
            let first = t
                .frequencies
                .iter()
                .map(|f| f.start)
                .min()
                .expect("frequency trip");
            (first.saturating_add(t.clock(0, true, equal_stops)), id)
        };
        // Clock offsets at the first and last stops bound every boarding
        // only after the graph has proved nondecreasing dwell and travel.
        // The general scan sorts candidates by actual time and original ID.
        ids.sort_unstable_by_key(order);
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
                    opens: bucket(order(&ids[0]).0),
                    through: bucket(through),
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
        // Intersect closed buckets. The half-open query's final
        // possible second exists because ready is below the horizon.
        // Each candidate still needs its exact boarding test.
        let first = bucket(ready);
        let last = bucket(horizon - 1);
        let hi = self.0.partition_point(|b| b.opens <= last);
        let lo = self.0[..hi].partition_point(|b| b.through < first);
        let length = ids.len();
        &ids[(lo * BLOCK).min(length)..(hi * BLOCK).min(length)]
    }
}

#[cfg(test)]
mod tests;
