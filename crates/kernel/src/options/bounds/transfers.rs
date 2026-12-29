//! Incoming walks for reverse departures and lower bounds. Count
//! eligible arcs before allocating. Both passes read the same immutable
//! rows, including any completed lower or exact station search.
use super::{Network, Vehicles};

type Edge = (u32, i32);

pub(super) struct Incoming {
    starts: Box<[usize]>,
    edges: Box<[Edge]>,
    /// The inclusive largest admitted distance and the first rejected
    /// distance bound the interval of cutoffs that give this exact array.
    admitted: i32,
    excluded: Option<i32>,
    /// A timed walk can use a shared optimistic distance. A reference
    /// walk uses the compiled table. Never mix the two sources.
    alternate: bool,
    common: bool,
}

impl Incoming {
    pub(super) fn new(net: &Network, vehicles: &Vehicles) -> Option<Self> {
        // A transfer can only start after a ride. Street access and
        // egress do not create off-vehicle transfer origins. Leave all
        // station vertices in the walking graph.
        let positions = &vehicles.pos_of_stop;
        let sources = positions
            .iter()
            .enumerate()
            .filter(|(_, stops)| !stops.is_empty());
        let candidates = |source| {
            let row = net.transfers.lower_bound_row(source)?;
            Some(
                row.iter()
                    .copied()
                    .filter(|&(target, _)| !positions[target as usize].is_empty()),
            )
        };

        let mut starts = vec![0usize; positions.len() + 1];
        let mut admitted = 0;
        let mut excluded = None;
        let limit = net.cfg.max_transfer_mm;
        for (source, _) in sources.clone() {
            for (target, mm) in candidates(source)? {
                if mm <= limit {
                    starts[target as usize] += 1;
                    admitted = admitted.max(mm);
                } else {
                    excluded = Some(excluded.unwrap_or(i32::MAX).min(mm));
                }
            }
        }
        let mut end = 0;
        for offset in &mut starts {
            end += *offset;
            *offset = end;
        }
        let mut edges = vec![(0, 0); end];
        // Prepend in reverse source and row order. The cursors move
        // from the exclusive ends to the starts. Tied and repeated
        // edges keep their original sequence without a second index.
        for (source, _) in sources.rev() {
            for (target, mm) in candidates(source)?.rev().filter(|&(_, mm)| mm <= limit) {
                let cursor = &mut starts[target as usize];
                *cursor -= 1;
                edges[*cursor] = (source as u32, mm);
            }
        }
        Some(Self {
            starts: starts.into_boxed_slice(),
            edges: edges.into_boxed_slice(),
            admitted,
            excluded,
            alternate: net.transfers.rate().is_some(),
            common: net.transfers.common_lower_bounds(),
        })
    }

    pub(super) fn reusable(&self, net: &Network) -> bool {
        let limit = net.cfg.max_transfer_mm;
        self.common
            && self.alternate == net.transfers.rate().is_some()
            && self.admitted <= limit
            && self.excluded.is_none_or(|first| limit < first)
    }

    #[inline]
    pub(super) fn row(&self, stop: usize) -> &[Edge] {
        &self.edges[self.starts[stop]..self.starts[stop + 1]]
    }

    pub(super) fn payload(&self) -> usize {
        size_of_val(self.starts.as_ref()) + size_of_val(self.edges.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{
        search::{Cache, Config},
        Criteria,
    };
    use crate::{build_from_bytes, BuildOptions, TimingPolicy};
    use std::sync::Arc;

    fn config(rate: i32, limit: i32) -> Config {
        Config {
            timing: TimingPolicy::default(),
            max_rides: 2,
            max_t: 3600,
            walk_mms: rate,
            max_transfer_mm: limit,
            criteria: Criteria {
                time: true,
                walk: false,
                transfers: false,
                fare: false,
            },
            max_fare: i32::MAX,
        }
    }

    #[test]
    fn share_only_distances_with_the_same_eligible_edges() {
        let line = include_bytes!("../../../../../tests/fixtures/fixture.zip").as_slice();
        let graph = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[("a.zip", line)],
            &BuildOptions::default(),
        )
        .unwrap();
        let (layer, _) = graph.transit_parts().unwrap();
        let mut rows = vec![Vec::new(); layer.n_stops()];
        let mut served = layer
            .patterns_for_stop
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.is_empty())
            .map(|(i, _)| i);
        let s = served.next().unwrap();
        let t = served.next().unwrap() as u32;
        rows[s] = vec![(t, 42_999), (t, 43_001)];
        let table = rows.into();
        let active = vec![true; layer.n_services()];
        let allowed = vec![true; layer.n_patterns()];
        let cache = Cache::default();
        let make = |rate, limit| {
            Network::new(
                layer,
                &table,
                &allowed,
                &active,
                None,
                config(rate, limit),
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap()
            .graph
            .unwrap()
        };
        let slow = make(1000, 42_999);
        let fast = make(1500, 43_000);
        let walks = |g: &super::super::Graph| g.incoming_walks(t as usize).collect::<Vec<_>>();
        assert!(Arc::ptr_eq(&slow.rev_transfers, &fast.rev_transfers));
        assert_eq!(walks(&slow), [(s as u32, 42)]);
        assert_eq!(walks(&fast), [(s as u32, 28)]);
        let wider = make(1500, 43_001);
        assert!(!Arc::ptr_eq(&fast.rev_transfers, &wider.rev_transfers));
        assert_eq!(walks(&wider), [(s as u32, 28), (s as u32, 28)]);
        let narrow = make(1000, 42_998);
        assert!(walks(&narrow).is_empty());
        assert_eq!(walks(&slow), [(s as u32, 42)]);
    }

    #[test]
    fn separate_compiled_rows_from_shared_station_bounds() {
        use crate::{CancelToken, PathwayTiming};
        let graph = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "station.zip",
                include_bytes!("../../../../../tests/fixtures/station_change.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let (layer, data) = graph.transit_parts().unwrap();
        let active = vec![true; layer.n_services()];
        let allowed = vec![true; layer.n_patterns()];
        let cache = Cache::default();
        let make = |kmh, timing| {
            let view = graph
                .at_pathway_speed(kmh, timing, &CancelToken::new())
                .unwrap();
            let table = &view.as_ref().unwrap_or(data).transfers;
            let rate = table.rate().map_or(1000, |r| r.mms);
            Network::new(
                layer,
                table,
                &allowed,
                &active,
                None,
                config(rate, i32::MAX),
                cache.reader(&crate::CancelToken::new()),
            )
            .unwrap()
            .graph
            .unwrap()
            .rev_transfers
            .clone()
        };
        let base = make(3.6, PathwayTiming::PerStep);
        let otp = make(3.6, PathwayTiming::Otp);
        let other = make(5.4, PathwayTiming::WalkSpeed);
        let back = make(3.6, PathwayTiming::PerStep);
        assert!(!Arc::ptr_eq(&base, &otp));
        assert!(Arc::ptr_eq(&otp, &other));
        assert!(!Arc::ptr_eq(&other, &back));
        assert_eq!(base.edges, back.edges);
        assert_eq!(base.starts, back.starts);
    }

    #[test]
    fn transpose_directed_walks_in_order_without_spare_slots() {
        let line = include_bytes!("../../../../../tests/fixtures/fixture.zip").as_slice();
        let graph = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[("a.zip", line), ("b.zip", line), ("c.zip", line)],
            &BuildOptions::default(),
        )
        .unwrap();
        let (layer, _) = graph.transit_parts().unwrap();
        let n = layer.n_stops();
        let active = vec![true; layer.n_services()];
        let empty = vec![Vec::new(); n].into();
        let mut rows = vec![Vec::new(); n];
        for (i, row) in rows.iter_mut().enumerate() {
            if i % 4 == 0 {
                continue;
            }
            for j in (0..n - 1).rev() {
                let mm = match (i + j) % 3 {
                    0 => 59_999,
                    1 => 60_000,
                    _ => 60_001,
                };
                row.push((j as u32, mm));
                if j == 2 {
                    row.push((j as u32, 0));
                }
            }
        }
        let walks = rows.clone().into();
        for omit in [false, true] {
            let allowed = (0..layer.n_patterns())
                .map(|i| !omit || i % 2 == 0)
                .collect::<Vec<_>>();
            let served = |i: usize| {
                layer.patterns_for_stop[i]
                    .iter()
                    .any(|&p| allowed[p as usize])
            };
            for cap in [0, 59_999, 60_000, 60_001] {
                for speed in [875, 1000, 1500] {
                    let build = |table: &crate::transit::speed::Transfers| {
                        Network::new(
                            layer,
                            table,
                            &allowed,
                            &active,
                            None,
                            config(speed, cap),
                            Cache::default().reader(&crate::CancelToken::new()),
                        )
                        .unwrap()
                        .graph
                        .unwrap()
                    };
                    let actual = build(&walks);
                    let mut count = 0;
                    for target in 0..n {
                        let mut reference = Vec::new();
                        for (source, row) in rows.iter().enumerate() {
                            for &(to, mm) in row {
                                if to as usize == target
                                    && mm <= cap
                                    && served(target)
                                    && served(source)
                                {
                                    reference.push((source as u32, mm / speed));
                                }
                            }
                        }
                        assert!(actual.incoming_walks(target).eq(reference.iter().copied()));
                        count += reference.len();
                    }
                    assert_eq!(
                        actual.payload() - build(&empty).payload(),
                        count * size_of::<(u32, i32)>()
                    );
                }
            }
        }
    }
}
