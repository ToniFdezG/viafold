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
    parents: BTreeMap<u32, u32>,
    /// Type 4 and 5 rules require block-aware in-seat routing.
    pub(super) linked: u64,
    from_trips: HashSet<u32>,
    to_trips: HashSet<u32>,
    from_routes: HashSet<u32>,
}

impl Rules {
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
            .any(|r| r.trips.iter().any(|t| !t.is_empty()));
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
                self.linked += 1;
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
        self.rows
            .sort_unstable_by(|a, b| (a.stops, &a.ids).cmp(&(b.stops, &b.ids)));
        if self
            .rows
            .windows(2)
            .any(|p| p[0].stops == p[1].stops && p[0].ids == p[1].ids)
        {
            return Err("duplicate transfer selector".into());
        }
        for r in &self.rows {
            if matches!(r.ids[0], Selector::Trip(_)) {
                self.from_trips.insert(r.stops[0]);
            }
            if matches!(r.ids[1], Selector::Trip(_)) {
                self.to_trips.insert(r.stops[1]);
            }
            if matches!(r.ids[0], Selector::Route(_)) {
                self.from_routes.insert(r.stops[0]);
            }
        }
        Ok(())
    }

    fn includes(&self, set: &HashSet<u32>, stop: u32) -> bool {
        !set.is_empty()
            && (set.contains(&stop) || self.parents.get(&stop).is_some_and(|p| set.contains(p)))
    }
    pub fn depends_on_arrival(&self, stop: u32) -> bool {
        self.includes(&self.from_trips, stop)
    }
    pub fn depends_on_route(&self, stop: u32) -> bool {
        self.includes(&self.from_routes, stop)
    }
    pub fn needs_all_trips(&self, stops: &[u32]) -> bool {
        (!self.from_trips.is_empty() || !self.to_trips.is_empty())
            && stops
                .iter()
                .any(|&s| self.depends_on_arrival(s) || self.includes(&self.to_trips, s))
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
        to.u64(self.linked);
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
        let linked = src.u64()?;
        let mut rules = Self {
            linked,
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
