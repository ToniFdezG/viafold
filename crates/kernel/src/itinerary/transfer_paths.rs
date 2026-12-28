//! Keep short transfer paths between timetable replay and reconstruction.
//! Keys and edge IDs are local to one pair on one immutable graph.

use super::geom::line_length_m;
use super::links::Links;
use super::{street_edge_line, Leg};
use crate::street::p2p::{Router, NONE};
use crate::street::StreetNetwork;

const MAX_TRACES: usize = 8;
const MAX_EDGES: usize = 256;

#[derive(Default)]
pub(super) struct TransferPaths {
    paths: Vec<Trace>,
}

struct Trace {
    stops: (u32, u32),
    edges: Box<[u32]>,
    links: Links,
}

impl TransferPaths {
    /// Store the chosen edge order and indoor steps, never a search tree.
    /// Advanced queries with OSM link lists use the ordinary replay path.
    pub(super) fn remember(&mut self, stops: (u32, u32), router: &Router, last: u32) {
        if self.paths.len() == MAX_TRACES {
            return;
        }
        let mut edges = Vec::new();
        let mut id = last;
        while id != NONE {
            let state = &router.states[id as usize];
            if state.back_edge >= 0 {
                if edges.len() == MAX_EDGES {
                    return;
                }
                edges.push(state.back_edge as u32);
            }
            id = state.back;
        }
        edges.reverse();
        self.paths.push(Trace {
            stops,
            edges: edges.into_boxed_slice(),
            links: Links::default().with_station(router, last, false),
        });
    }

    /// The chosen timetable supplies the duration, including allowances.
    /// Reuse only the street data which was fixed across the probes.
    pub(super) fn draw(&self, net: &StreetNetwork, from: u32, to: u32, leg: &mut Leg) -> bool {
        let Some(trace) = self.paths.iter().find(|t| t.stops == (from, to)) else {
            return false;
        };
        leg.line = street_edge_line(net, trace.edges.iter().copied());
        leg.distance = line_length_m(&leg.line);
        leg.links = trace.links.clone();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::itinerary::{street_path_line, ItineraryParams};
    use crate::street::Mode;

    #[test]
    fn directed_traces_preserve_geometry_and_have_bounded_lifetimes() {
        let graph = crate::build_from_bytes(
            include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
            &[],
            &crate::BuildOptions::default(),
        )
        .unwrap();
        let net = graph.street();
        let mut router = Router::new(net, Mode::Walk, ItineraryParams::default().req(), false);
        router.time_limit = 300;
        router.set_origin_vertex(0);
        router.route(&crate::CancelToken::default());
        let last = (router.states.len() - 1) as u32;
        assert!(last > 1);
        let mut traces = TransferPaths::default();
        for from in 0..=MAX_TRACES as u32 {
            traces.remember((from, 42), &router, last);
        }
        let mut leg = Leg {
            mode: "WALK".into(),
            duration: 123,
            wait: 0,
            route: String::new(),
            line: Vec::new(),
            distance: 0,
            links: Links::default(),
            ride: None,
            expected_wait: false,
        };
        assert!(!traces.draw(net, 42, 0, &mut leg));
        assert!(!traces.draw(net, MAX_TRACES as u32, 42, &mut leg));
        assert!(traces.draw(net, 0, 42, &mut leg));
        assert_eq!(leg.duration, 123);
        assert_eq!(leg.line, street_path_line(&router, last));
        assert_eq!(leg.distance, line_length_m(&leg.line));

        let mut long = TransferPaths::default();
        let mut prev = last;
        for _ in 0..MAX_EDGES {
            let mut next = router.states[last as usize].clone();
            next.back = prev;
            prev = router.states.len() as u32;
            router.states.push(next);
        }
        long.remember((0, 42), &router, prev);
        assert!(long.paths.is_empty());
    }
}
