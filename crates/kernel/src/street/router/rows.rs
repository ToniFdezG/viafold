// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Reuse one search per worker. Send reachable destinations to the
//! reducer in input order without collecting a second row of seconds.

use super::{
    find_split, link_points, route, time_to_point, Mode, ModeGraph, RouteParams, Search, Speeds,
    Split, StreetNetwork,
};
use crate::rows::Rows;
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
}

impl<'a> StreetRows<'a> {
    pub(crate) fn new(
        base: &'a StreetNetwork,
        mode: Mode,
        params: &'a RouteParams,
    ) -> Result<Self, RouteError> {
        params.validate()?;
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
        .ok_or(RouteError::Cancelled)
    }

    pub(super) fn minutes(
        &self,
        origins: &[(f64, f64)],
        destinations: &[(f64, f64)],
    ) -> Result<Vec<Option<u32>>, RouteError> {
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
        rows.fill(width, empty, |i, scratch: &mut Scratch, row| {
            if row.is_empty() {
                return Ok(());
            }
            let (lat, lon) = origins[i];
            let Some(origin) = find_split(net, lat, lon, self.graph.mode(), &mut scratch.split)
            else {
                return Ok(());
            };
            let search = scratch.search.get_or_insert_with(|| Search::new(net));
            route(net, &self.graph, &origin, p.max_trip_duration * 60, search);
            for (j, split) in links.iter().enumerate() {
                p.cancel.check_every(j, 1024)?;
                if let Some(seconds) = split
                    .as_ref()
                    .and_then(|d| time_to_point(net, &self.graph, &origin, d, search))
                {
                    record(row, j, seconds);
                }
            }
            Ok(())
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
