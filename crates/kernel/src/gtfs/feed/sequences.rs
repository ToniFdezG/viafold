// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Build dense, ordered rows for the two largest GTFS tables.
//! Sorting is per trip or shape. Input order across IDs is irrelevant.
use super::{table, Archive, Feed, GtfsError, StopTime};
use std::collections::HashMap;

/// A row is atomic. Replacing a coordinate must replace its distance too,
/// including a missing distance that invalidates a previous value.
#[derive(Clone, Debug)]
pub(crate) struct ShapePoint {
    sequence: i32,
    pub point: [f64; 2],
    pub distance: f64,
}

pub(in crate::gtfs) fn push<T, S: std::hash::BuildHasher>(
    groups: &mut HashMap<String, Vec<T>, S>,
    id: &str,
    row: T,
) {
    if let Some(rows) = groups.get_mut(id) {
        rows.push(row);
    } else {
        groups.insert(id.to_owned(), vec![row]);
    }
}

/// Keep the last complete row for each sequence number, just like
/// inserting rows in file order into an ordered map. Most feeds
/// already have strictly increasing sequences within each group.
pub(in crate::gtfs) fn order<T, S>(
    groups: &mut HashMap<String, Vec<T>, S>,
    sequence: impl Fn(&T) -> i32,
) {
    for rows in groups.values_mut() {
        if !rows.is_sorted_by(|a, b| sequence(a) < sequence(b)) {
            rows.reverse();
            rows.sort_by_key(&sequence);
            rows.dedup_by_key(|row| sequence(row));
        }
    }
}

/// Compile stop identifiers against the file's own stop order.
/// Keep the per-call storage independent of the validation report.
pub(in crate::gtfs) struct Calls<'a> {
    stops: HashMap<&'a str, usize>,
    rows: &'a mut HashMap<String, Vec<StopTime>>,
    flex: &'a mut std::collections::HashSet<String>,
}

impl Calls<'_> {
    pub(in crate::gtfs) fn stop_row(&self, name: &str) -> usize {
        self.stops.get(name).copied().unwrap_or(usize::MAX)
    }

    pub(in crate::gtfs) fn add(&mut self, trip: &str, flex: bool, call: StopTime) {
        // Even a replaced row can declare the whole trip flexible.
        if flex {
            self.flex.insert(trip.to_owned());
        }
        push(self.rows, trip, call);
    }

    pub(in crate::gtfs) fn finish(self) {
        order(self.rows, |c| c.stop_sequence);
    }
}

impl Feed {
    pub(in crate::gtfs) fn calls(&mut self) -> Calls<'_> {
        Calls {
            stops: self
                .stops
                .iter()
                .enumerate()
                .map(|(i, s)| (s.stop_id.as_str(), i))
                .collect(),
            rows: &mut self.stop_times,
            flex: &mut self.flex_trips,
        }
    }

    pub(in crate::gtfs) fn point(
        &mut self,
        id: &str,
        sequence: i32,
        point: [f64; 2],
        distance: f64,
    ) {
        push(
            &mut self.shapes,
            id,
            ShapePoint {
                sequence,
                point,
                distance,
            },
        );
    }

    pub(in crate::gtfs) fn finish_shapes(&mut self) {
        order(&mut self.shapes, |p| p.sequence);
    }

    pub(super) fn read_calls(&mut self, archive: &Archive) -> Result<(), GtfsError> {
        let mut calls = self.calls();
        let mut table_has_flex = None;
        table(archive, "stop_times.txt", |f| {
            let Some(trip) = f.opt("trip_id") else { return };
            let has_flex = *table_has_flex.get_or_insert_with(|| {
                crate::gtfs::validate::FLEX_FIELDS
                    .iter()
                    .any(|c| f.h.col(c).is_some())
            });
            let flex = has_flex
                && crate::gtfs::validate::FLEX_FIELDS
                    .iter()
                    .any(|c| f.opt(c).is_some());
            calls.add(
                trip,
                flex,
                StopTime {
                    arrival: f.time("arrival_time"),
                    departure: f.time("departure_time"),
                    stop_row: calls.stop_row(f.str("stop_id")),
                    stop_sequence: f.int("stop_sequence", 0),
                    approximate: f.int("timepoint", 1) != 1,
                    pickup_type: f.int("pickup_type", 0),
                    drop_off_type: f.int("drop_off_type", 0),
                    shape_dist: f.double("shape_dist_traveled"),
                },
            );
        })?;
        calls.finish();
        Ok(())
    }

    pub(super) fn read_shapes(&mut self, archive: &Archive) -> Result<(), GtfsError> {
        table(archive, "shapes.txt", |f| {
            let Some(id) = f.opt("shape_id") else { return };
            self.point(
                id,
                f.int("shape_pt_sequence", 0),
                [f.double("shape_pt_lon"), f.double("shape_pt_lat")],
                f.double("shape_dist_traveled"),
            );
        })?;
        self.finish_shapes();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn unsorted_rows_and_repeated_sequences_keep_the_last_complete_record() {
        let mut groups = HashMap::new();
        let mut expected = HashMap::new();
        let mut seed = 41_u32;
        for i in 0..5_000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let name = ["A", "B", "C", "D", "E", "F", "G"][(seed % 7) as usize];
            let seq = match name {
                "A" => i,
                "B" => i32::MIN,
                "C" => -i,
                "D" => i32::MAX,
                _ => ((seed >> 12) % 70) as i32 - 40,
            };
            let row = (seq, i, (i % 3 != 0).then_some(seed));
            push(&mut groups, name, row);
            expected
                .entry(name)
                .or_insert_with(BTreeMap::new)
                .insert(seq, row);
        }
        order(&mut groups, |r| r.0);
        for (name, rows) in expected {
            assert_eq!(groups[name], rows.into_values().collect::<Vec<_>>());
        }
    }
}
