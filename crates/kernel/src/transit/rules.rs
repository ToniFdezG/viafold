//! GTFS transfer constraints for detailed passenger searches.
//! Resolve station inheritance at lookup without expanding every pair of
//! platforms. IDs are local to the same feed as their indexed stops.

use crate::gtfs::feed::Feed;
use crate::saved::io::{all_below, Read, Sink, Source};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Syntactic guard only. Civil conversion requires the caller's zone database.
pub(super) fn valid_zone(z: &str) -> bool {
    z.len() <= 255
        && z.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        })
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Selector {
    Any,
    Route(String),
    Trip(String),
}

impl Selector {
    fn parse(route: String, trip: String) -> Self {
        if !trip.is_empty() {
            Self::Trip(trip)
        } else if !route.is_empty() {
            Self::Route(route)
        } else {
            Self::Any
        }
    }
    fn route(&self) -> &str {
        match self {
            Self::Route(r) => r,
            _ => "",
        }
    }
    fn trip(&self) -> &str {
        match self {
            Self::Trip(t) => t,
            _ => "",
        }
    }
    // Both trips > trip and route > trip > both routes > route > stop pair.
    fn rank(&self, id: &Call<'_>) -> Option<u8> {
        match self {
            Self::Any => Some(0),
            Self::Route(r) if r == id.route => Some(1),
            Self::Trip(t) if t == id.trip => Some(3),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Rule {
    stops: [u32; 2],
    ids: [Selector; 2],
    /// Required gap in seconds. i32::MAX forbids this connection.
    minimum: i32,
}

/// Identity at alighting or boarding. The indexed stop scopes both IDs.
pub(crate) struct Call<'a> {
    pub stop: u32,
    pub route: &'a str,
    pub trip: &'a str,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Rules {
    rows: Vec<Rule>,
    /// Recomputed on build and reload. Zero-time rules by themselves
    /// cannot forbid a boarding or impose extra waiting.
    constrained: bool,
    parents: BTreeMap<u32, u32>,
    pub(super) links: super::links::Links,
    /// One byte per indexed stop when transfer rules exist, rebuilt
    /// after loading. Children inherit membership without expanding pairs.
    flags: Vec<u8>,
}

const FROM_STOP: u8 = 1;
const TO_STOP: u8 = 2;
const FROM_ROUTE: u8 = 4;
const FROM_TRIP: u8 = 8;
const TO_TRIP: u8 = 16;

impl Rules {
    pub(crate) fn constrains_changes(&self) -> bool {
        self.constrained
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn add(&mut self, feed: &Feed, index: &HashMap<&str, u32>) -> Result<(), String> {
        if feed.connections.is_empty() {
            return Ok(());
        }
        let needs_trips = feed
            .connections
            .iter()
            .any(|r| r.kind < 4 && r.trips.iter().any(|t| !t.is_empty()));
        let trips: HashMap<_, _> = if needs_trips {
            feed.trips
                .iter()
                .map(|t| (t.trip_id.as_str(), t.route_id.as_deref()))
                .collect()
        } else {
            HashMap::new()
        };
        let routes: HashSet<_> = feed.routes.iter().map(|r| r.route_id.as_str()).collect();
        let mut stations = HashSet::new();
        for row in &feed.connections {
            if matches!(row.kind, 4 | 5) {
                continue;
            }
            let mut ids = [Selector::Any, Selector::Any];
            let mut stops = [0; 2];
            for i in 0..2 {
                stops[i] = *index
                    .get(row.stops[i].as_str())
                    .ok_or("transfer references unknown stop")?;
                stations.insert(stops[i]);
                let route = &row.routes[i];
                let trip = &row.trips[i];
                if !route.is_empty() && !routes.contains(route.as_str()) {
                    return Err("transfer references unknown route".into());
                }
                if !trip.is_empty() {
                    let actual = *trips
                        .get(trip.as_str())
                        .ok_or("transfer references unknown trip")?;
                    if !route.is_empty() && actual != Some(route.as_str()) {
                        return Err("transfer route does not match trip".into());
                    }
                }
                ids[i] = Selector::parse(route.clone(), trip.clone());
            }
            // Timed connections do not move a vehicle in a static timetable.
            let minimum = match row.kind {
                0 | 1 => 0,
                2 if (0..i32::MAX).contains(&row.minimum) => row.minimum,
                2 => return Err("transfer requires a nonnegative min_transfer_time".into()),
                3 => i32::MAX,
                _ => return Err("invalid transfer_type".into()),
            };
            self.rows.push(Rule {
                stops,
                ids,
                minimum,
            });
        }
        for stop in &feed.stops {
            if let Some(&v) = index.get(stop.parent_station.as_str()) {
                if stations.contains(&v) && stop.location_type == 0 {
                    self.parents.insert(index[stop.stop_id.as_str()], v);
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(&mut self) -> Result<(), String> {
        self.links.finish()?;
        self.constrained = self.rows.iter().any(|rule| rule.minimum > 0);
        self.rows
            .sort_unstable_by(|a, b| (a.stops, &a.ids).cmp(&(b.stops, &b.ids)));
        if self
            .rows
            .windows(2)
            .any(|p| p[0].stops == p[1].stops && p[0].ids == p[1].ids)
        {
            return Err("duplicate transfer selector".into());
        }
        let last = self
            .rows
            .iter()
            .flat_map(|r| r.stops)
            .chain(self.parents.keys().copied())
            .max();
        self.flags = vec![0; last.map_or(0, |v| v as usize + 1)];
        for r in &self.rows {
            let [from, to] = r.stops.map(|s| s as usize);
            self.flags[from] |= FROM_STOP;
            self.flags[to] |= TO_STOP;
            if matches!(r.ids[0], Selector::Trip(_)) {
                self.flags[from] |= FROM_TRIP;
            }
            if matches!(r.ids[1], Selector::Trip(_)) {
                self.flags[to] |= TO_TRIP;
            }
            if matches!(r.ids[0], Selector::Route(_)) {
                self.flags[from] |= FROM_ROUTE;
            }
        }
        for (&child, &parent) in &self.parents {
            let inherited = self.mask(parent);
            self.flags[child as usize] |= inherited;
        }
        Ok(())
    }

    fn mask(&self, stop: u32) -> u8 {
        self.flags.get(stop as usize).copied().unwrap_or_default()
    }

    pub fn applies_from(&self, stop: u32) -> bool {
        self.mask(stop) & FROM_STOP != 0
    }
    pub fn applies_to(&self, stop: u32) -> bool {
        self.mask(stop) & TO_STOP != 0
    }
    pub fn depends_on_arrival(&self, stop: u32) -> bool {
        self.mask(stop) & FROM_TRIP != 0
    }
    pub fn depends_on_departure(&self, stop: u32) -> bool {
        self.mask(stop) & TO_TRIP != 0
    }
    pub fn depends_on_route(&self, stop: u32) -> bool {
        self.mask(stop) & FROM_ROUTE != 0
    }
    pub fn needs_all_trips(&self, stops: &[u32]) -> bool {
        !self.flags.is_empty()
            && stops
                .iter()
                .any(|&s| self.mask(s) & (FROM_TRIP | TO_TRIP) != 0)
    }

    /// The published minimum includes the walk. The physical transfer and
    /// configured boarding policy may require more time. For an invalid tie
    /// between equally specific rules use the stricter constraint.
    pub fn minimum(&self, from: Call<'_>, to: Call<'_>) -> i32 {
        if self.rows.is_empty() {
            return 0;
        }
        let mut best = (0, 0);
        let keys = |s| std::iter::once(s).chain(self.parents.get(&s).copied());
        for a in keys(from.stop) {
            for b in keys(to.stop) {
                let stops = [a, b];
                let start = self.rows.partition_point(|r| r.stops < stops);
                for r in self.rows[start..].iter().take_while(|r| r.stops == stops) {
                    if let (Some(a), Some(b)) = (r.ids[0].rank(&from), r.ids[1].rank(&to)) {
                        best = best.max((a + b, r.minimum));
                    }
                }
            }
        }
        best.1
    }

    pub(super) fn save(&self, to: &mut Sink) {
        self.links.save(to);
        to.column(self.parents.len(), self.parents.keys().copied());
        to.column(self.parents.len(), self.parents.values().copied());
        let n = self.rows.len();
        to.column(n, self.rows.iter().map(|r| r.minimum));
        for k in 0..2 {
            to.column(n, self.rows.iter().map(|r| r.stops[k]));
            to.strings(n, self.rows.iter().map(|r| r.ids[k].route()));
            to.strings(n, self.rows.iter().map(|r| r.ids[k].trip()));
        }
    }

    pub(super) fn load(src: &mut Source, ids: &[String]) -> Read<Self> {
        let mut rules = Self {
            links: super::links::Links::load(src, ids)?,
            ..Default::default()
        };
        let children: Vec<u32> = src.vec()?;
        let parents = src.vec_of(children.len(), "transfer parent links")?;
        let size = ids.len();
        all_below(&children, size, "platforms")?;
        all_below(&parents, size, "stations")?;
        let same_feed = |a: u32, b: u32| {
            ids[a as usize].split_once(':').map(|x| x.0)
                == ids[b as usize].split_once(':').map(|x| x.0)
        };
        for (c, p) in children.into_iter().zip(parents) {
            if c == p || !same_feed(c, p) || rules.parents.insert(c, p).is_some() {
                return Err("invalid station link".into());
            }
        }
        let minimum: Vec<i32> = src.vec()?;
        let n = minimum.len();
        if minimum.iter().any(|&s| s < 0) {
            return Err("invalid transfer minimum".into());
        }
        let mut sides = Vec::new();
        for _ in 0..2 {
            let stops: Vec<u32> = src.vec_of(n, "transfer stop IDs")?;
            all_below(&stops, size, "transfer stops")?;
            let routes = src.strings(n, "transfer route IDs")?;
            let trips = src.strings(n, "transfer trip IDs")?;
            sides.push(stops.into_iter().zip(routes).zip(trips));
        }
        let first = sides.remove(0);
        let second = sides.remove(0);
        for ((a, b), minimum) in first.zip(second).zip(minimum) {
            let ((from, r), t) = a;
            let ((to, s), u) = b;
            if !same_feed(from, to)
                || (!r.is_empty() && !t.is_empty())
                || (!s.is_empty() && !u.is_empty())
            {
                return Err("invalid transfer selector".into());
            }
            rules.rows.push(Rule {
                stops: [from, to],
                ids: [Selector::parse(r, t), Selector::parse(s, u)],
                minimum,
            });
        }
        rules.finish()?;
        Ok(rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::bounds::Bounds;
    use crate::options::search::{Cache, Config, Network, Search, StopLeg};
    use crate::options::Criteria;
    use crate::{build_from_bytes, BuildOptions, CancelToken, TimingPolicy};

    #[test]
    fn indices_follow_platform_parents_in_the_correct_direction() {
        let mut rules = Rules::default();
        rules.parents.insert(11, 1);
        rules.parents.insert(12, 2);
        rules.parents.insert(13, 2);
        rules.rows = vec![
            Rule {
                stops: [1, 2],
                ids: [Selector::Trip("A".into()), Selector::Trip("B".into())],
                minimum: 180,
            },
            Rule {
                stops: [12, 3],
                ids: [Selector::Route("R".into()), Selector::Any],
                minimum: i32::MAX,
            },
        ];
        rules.finish().unwrap();
        for stop in [1, 11] {
            assert!(rules.applies_from(stop));
            assert!(rules.depends_on_arrival(stop));
            assert!(!rules.applies_to(stop));
        }
        for stop in [2, 12, 13] {
            assert!(rules.applies_to(stop));
            assert!(rules.depends_on_departure(stop));
            assert!(!rules.depends_on_arrival(stop));
        }
        assert!(rules.depends_on_route(12));
        assert!(!rules.applies_from(13));
        assert!(!rules.applies_from(3));
        assert!(!rules.applies_to(110));
        assert!(!rules.needs_all_trips(&[3, 4, 5]));
        assert!(rules.needs_all_trips(&[4, 13]));
        let call = |stop, trip| Call {
            stop,
            trip,
            route: "R",
        };
        assert_eq!(rules.minimum(call(11, "A"), call(13, "B")), 180);
        assert_eq!(rules.minimum(call(11, "A"), call(13, "C")), 0);
        assert_eq!(rules.minimum(call(12, "B"), call(3, "D")), i32::MAX);
    }

    /// The reference deliberately retains the incoming stop on every
    /// transfer and checks every departure vehicle individually.
    #[test]
    fn sparse_rule_lookup_matches_a_conservative_scan_at_every_destination() {
        let cancel = CancelToken::default();
        for feed in [
            include_bytes!("../../../../tests/fixtures/station_minimum.zip").as_slice(),
            include_bytes!("../../../../tests/fixtures/station_closed.zip"),
            include_bytes!("../../../../tests/fixtures/different_platforms.zip"),
            include_bytes!("../../../../tests/fixtures/later_inbound.zip"),
            include_bytes!("../../../../tests/fixtures/specific_change.zip"),
        ] {
            let network = build_from_bytes(
                include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
                &[("test.zip", feed)],
                &BuildOptions::default(),
            )
            .unwrap();
            let (layer, data) = network.transit_parts().unwrap();
            let n = layer.n_stops();
            let mut reference = layer.clone();
            reference.changes.flags.resize(n, 0);
            for flag in &mut reference.changes.flags {
                *flag |= FROM_STOP | TO_STOP | TO_TRIP;
            }
            let leg = |s| StopLeg {
                stop: s as u32,
                secs: 1,
                walk: 1,
            };
            let mut search = Search::default();
            let bounds = Bounds::none(n);
            for allow_estimates in [false, true] {
                for (slack, after_minimum) in [
                    (0, false),
                    (61, false),
                    (120, false),
                    (1, true),
                    (120, true),
                ] {
                    let config = Config {
                        timing: TimingPolicy {
                            allow_estimates,
                            transfer_slack_s: slack,
                            slack_after_minimum: after_minimum,
                            ..Default::default()
                        },
                        max_rides: 3,
                        max_t: 3600,
                        walk_mms: 1000,
                        max_transfer_mm: 1_000_000,
                        criteria: Criteria {
                            time: true,
                            walk: true,
                            transfers: true,
                            fare: false,
                        },
                        max_fare: i32::MAX,
                    };
                    let compare = |layer| {
                        Network::new(
                            layer,
                            &data.transfers,
                            &vec![true; layer.n_patterns()],
                            &vec![true; layer.n_services()],
                            None,
                            config,
                            Cache::default().reader(&crate::CancelToken::new()),
                        )
                        .unwrap()
                    };
                    let indexed = compare(layer);
                    let all = compare(&reference);
                    for i in 0..n {
                        for j in 0..n {
                            for dep in [28499, 28738, 28739, 28859, 29401] {
                                let mut solve = |sn: &Network| {
                                    let mut answers = search
                                        .run(
                                            sn,
                                            crate::options::search::Probe {
                                                ceiling: None,
                                                departure: dep,
                                                deadline: None,
                                            },
                                            &[leg(i)],
                                            &[leg(j)],
                                            None,
                                            &bounds,
                                            &cancel,
                                        )
                                        .into_iter()
                                        .map(|a| (a.total, a.rides, a.walk))
                                        .collect::<Vec<_>>();
                                    answers.sort_unstable();
                                    answers
                                };
                                assert_eq!(
                                    solve(&indexed),
                                    solve(&all),
                                    "{i} to {j} at {dep}, slack {slack}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
