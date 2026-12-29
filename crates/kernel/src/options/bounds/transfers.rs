//! Incoming walks for reverse departures and lower bounds. Count
//! eligible arcs before allocating. Both passes read the same immutable
//! rows, including any completed lower or exact station search.
use super::{Network, Vehicles};

type Edge = (u32, i32);

pub(super) struct Incoming {
    starts: Box<[usize]>,
    edges: Box<[Edge]>,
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
        let eligible = |source| {
            let row = net.transfers.lower_bound_row(source)?;
            Some(row.iter().copied().filter(|&(target, mm)| {
                mm <= net.cfg.max_transfer_mm && !positions[target as usize].is_empty()
            }))
        };

        let mut starts = vec![0usize; positions.len() + 1];
        for (source, _) in sources.clone() {
            for (target, _) in eligible(source)? {
                starts[target as usize] += 1;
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
            for (target, mm) in eligible(source)?.rev() {
                let cursor = &mut starts[target as usize];
                *cursor -= 1;
                edges[*cursor] = (source as u32, mm / net.cfg.walk_mms);
            }
        }
        Some(Self {
            starts: starts.into_boxed_slice(),
            edges: edges.into_boxed_slice(),
        })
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
                            Config {
                                timing: TimingPolicy::default(),
                                max_rides: 2,
                                max_t: 3600,
                                walk_mms: speed,
                                max_transfer_mm: cap,
                                criteria: Criteria {
                                    time: true,
                                    walk: false,
                                    transfers: false,
                                    fare: false,
                                },
                                max_fare: i32::MAX,
                            },
                            &Cache::default(),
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
                        assert_eq!(actual.incoming_walks(target), reference);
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
