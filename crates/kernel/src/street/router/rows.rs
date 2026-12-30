// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Reuse one search per worker. Send reachable destinations to the
//! reducer in input order without collecting a second row of seconds.

use super::{
    find_split, link_points, route, time_to_point, Mode, ModeGraph, RouteParams, Search, Speeds,
    Split, StreetNetwork,
};
use crate::rows::Rows;
use crate::street::walk::{AccessLimits, PointAccess, CHECK_INTERVAL};
use crate::RouteError;

pub(crate) struct StreetRows<'a> {
    base: &'a StreetNetwork,
    scenario: Option<StreetNetwork>,
    graph: ModeGraph,
    params: &'a RouteParams,
}

#[derive(Default)]
struct Scratch {
    split: Vec<u32>,
    search: Option<Search>,
    walk: PointAccess,
}

impl<'a> StreetRows<'a> {
    pub(crate) fn new(
        base: &'a StreetNetwork,
        mode: Mode,
        params: &'a RouteParams,
    ) -> Result<Self, RouteError> {
        params.validate()?;
        params.cancel.check()?;
        let scenario =
            crate::street::scenario::scenario_network(base, &params.scenario, mode == Mode::Car)?;
        let graph = ModeGraph::new(
            scenario.as_ref().unwrap_or(base),
            mode,
            Speeds::new(params, mode),
            params.max_lts,
        );
        Ok(Self {
            base,
            scenario,
            graph,
            params,
        })
    }

    /// The scenario changes the origin's linkage and the search.
    /// Destination links refer to the unmodified graph in every mode.
    pub(crate) fn link(
        &self,
        destinations: &[(f64, f64)],
    ) -> Result<Vec<Option<Split>>, RouteError> {
        link_points(
            self.base,
            destinations.len(),
            |j| destinations[j],
            self.graph.mode(),
            self.params.n_threads,
            &self.params.cancel,
        )
    }

    pub(super) fn minutes(
        &self,
        origins: &[(f64, f64)],
        destinations: &[(f64, f64)],
    ) -> Result<Vec<Option<u32>>, RouteError> {
        if origins.is_empty() || destinations.is_empty() {
            self.params.cancel.check()?;
            return Ok(Vec::new());
        }
        if self.scenario.is_none() {
            if let Some(result) = crate::street::ch::travel_time_matrix(
                self.base,
                &self.graph,
                origins,
                destinations,
                self.params,
            ) {
                return result;
            }
        }
        let links = self.link(destinations)?;
        self.reduce(origins, &links, links.len(), None, |row, j, seconds| {
            let minutes = seconds / 60;
            if minutes <= i64::from(self.params.max_trip_duration) {
                row[j] = Some(minutes as u32);
            }
        })
    }

    /// Partial edges can exceed the trip limit. Keep the 64-bit total
    /// until the reducer chooses how to round it.
    fn reduce<T: Clone + Send>(
        &self,
        origins: &[(f64, f64)],
        links: &[Option<Split>],
        width: usize,
        empty: T,
        record: impl Fn(&mut [T], usize, i64) + Sync,
    ) -> Result<Vec<T>, RouteError> {
        let p = self.params;
        let net = self.scenario.as_ref().unwrap_or(self.base);
        let rows = Rows::new(origins.len(), p.n_threads, &p.cancel);
        let limits = AccessLimits {
            speed_mps: self.graph.sp.walk,
            seconds: p.max_trip_duration * 60,
            cancel: p.cancel.clone(),
        };
        rows.fill(width, empty, |i, scratch: &mut Scratch, row| {
            if row.is_empty() || links.is_empty() {
                return Ok(());
            }
            let (lat, lon) = origins[i];
            let Some(origin) = find_split(net, lat, lon, self.graph.mode(), &mut scratch.split)
            else {
                return Ok(());
            };
            let emit = |j, time| record(row, j, time);
            if self.graph.mode() == Mode::Walk {
                scratch.walk.start(net, &origin, &limits)?;
                visit(
                    links,
                    &p.cancel,
                    |dest| scratch.walk.time(&origin, dest, self.graph.sp.walk_mms),
                    emit,
                )
            } else {
                let search = scratch.search.get_or_insert_with(|| Search::new(net));
                route(net, &self.graph, &origin, limits.seconds, search);
                visit(
                    links,
                    &p.cancel,
                    |dest| time_to_point(net, &self.graph, &origin, dest, search),
                    emit,
                )
            }
        })
    }

    /// A finite clock must remain distinct from the unreachable sentinel.
    /// Missing destinations retain the reducer's initial value.
    pub(crate) fn seconds<T: Clone + Send>(
        &self,
        origins: &[(f64, f64)],
        links: &[Option<Split>],
        width: usize,
        empty: T,
        record: impl Fn(&mut [T], usize, i32) + Sync,
    ) -> Result<Vec<T>, RouteError> {
        self.reduce(origins, links, width, empty, |row, j, time| {
            record(row, j, time.min(i64::from(i32::MAX - 1)) as i32)
        })
    }
}

/// Keep input order and check even columns with no street link.
fn visit(
    links: &[Option<Split>],
    cancel: &crate::CancelToken,
    time: impl Fn(&Split) -> Option<i64>,
    mut record: impl FnMut(usize, i64),
) -> Result<(), RouteError> {
    for (j, split) in links.iter().enumerate() {
        cancel.check_every(j, CHECK_INTERVAL)?;
        if let Some(seconds) = split.as_ref().and_then(&time) {
            record(j, seconds);
        }
    }
    cancel.check()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::street::router::StreetEngine;

    const ORIGINS: &[(f64, f64)] = &[(38.90, -77.05), (38.905, -77.04), (0., 0.), (38.91, -77.03)];

    #[test]
    fn plain_walks_do_not_materialize_a_mode_table() {
        let net = crate::test_support::transfer_network();
        let p = RouteParams {
            n_threads: 3,
            engine: StreetEngine::Search,
            ..Default::default()
        };
        let rows = StreetRows::new(net.street(), Mode::Walk, &p).unwrap();
        let times = rows.minutes(ORIGINS, ORIGINS).unwrap();
        assert_eq!(times[0], Some(0));
        assert!(times[8..12].iter().all(Option::is_none));
        assert!(rows.graph.arcs.get().is_none());
    }

    #[test]
    fn retained_hierarchies_need_no_repricing() {
        let net = crate::test_support::transfer_network();
        let p = RouteParams {
            n_threads: 2,
            engine: StreetEngine::Hierarchy,
            ..Default::default()
        };
        for mode in [Mode::Walk, Mode::Bicycle, Mode::Car] {
            let first = StreetRows::new(net.street(), mode, &p).unwrap();
            let expected = first.minutes(ORIGINS, ORIGINS).unwrap();
            assert!(expected.iter().any(Option::is_some));
            let hit = StreetRows::new(net.street(), mode, &p).unwrap();
            assert_eq!(hit.minutes(ORIGINS, ORIGINS).unwrap(), expected);
            assert!(hit.graph.arcs.get().is_none(), "{mode:?}");
        }
    }

    #[test]
    fn cancellation_discards_the_last_destination_and_also_checks_empty_splits() {
        let net = crate::test_support::transfer_network();
        let p = RouteParams::default();
        let rows = StreetRows::new(net.street(), Mode::Walk, &p).unwrap();
        let links = rows.link(&ORIGINS[..1]).unwrap();
        let cancel = &p.cancel;
        let result = visit(&links, cancel, |_| Some(0), |_, _| cancel.cancel());
        assert_eq!(result, Err(crate::RouteError::Cancelled));
        let result = visit(
            &[None],
            cancel,
            |_| panic!("missing split"),
            |_, _| panic!("cancelled"),
        );
        assert_eq!(result, Err(crate::RouteError::Cancelled));
    }

    #[test]
    fn reducers_preserve_walking_seconds_and_distant_unreachable_points() {
        let net = crate::test_support::transfer_network();
        let street = net.street();
        for (speed, minutes) in [(0.01, 1), (3.6, 20), (4.52, 1092), (4.52, 1093)] {
            let p = RouteParams {
                walk_speed: speed,
                max_trip_duration: minutes,
                n_threads: 2,
                ..Default::default()
            };
            let rows = StreetRows::new(street, Mode::Walk, &p).unwrap();
            let links = rows.link(ORIGINS).unwrap();
            let actual = rows
                .seconds(ORIGINS, &links, ORIGINS.len(), None, |row, j, t| {
                    row[j] = Some(t)
                })
                .unwrap();
            let graph = ModeGraph::new(street, Mode::Walk, Speeds::new(&p, Mode::Walk), p.max_lts);
            let mut search = Search::new(street);
            let mut expected = Vec::new();
            for origin in &links {
                if let Some(origin) = origin {
                    route(street, &graph, origin, minutes * 60, &mut search);
                    expected.extend(links.iter().map(|dest| {
                        dest.as_ref()
                            .and_then(|d| time_to_point(street, &graph, origin, d, &search))
                            .map(|t| t.min(i64::from(i32::MAX - 1)) as i32)
                    }));
                } else {
                    expected.resize(expected.len() + links.len(), None);
                }
            }
            assert_eq!(actual, expected);
        }
    }
}
