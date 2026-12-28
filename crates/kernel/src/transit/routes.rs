// Pattern eligibility adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Route selection on a shared timetable. Keep pattern indices intact so
//! through links, frequency draws and leg provenance retain their identity.
use super::layer::{Pattern, TransitLayer};
use super::raptor::{route_type_mode, TransitMode};
use std::sync::Arc;

/// A validated set of GTFS feed and route IDs. Selectors compare names,
/// never indices from a different graph or service-day projection.
#[derive(Clone, Debug)]
pub struct RouteSelection {
    keys: Arc<[(String, String)]>,
    include: bool,
}

impl RouteSelection {
    /// Maximum number of distinct keys per query.
    pub const MAX_KEYS: usize = 256;

    pub(crate) fn permits(&self, key: Option<(&str, &str)>) -> bool {
        let found = key.is_some_and(|k| {
            self.keys
                .binary_search_by(|(feed, id)| (feed.as_str(), id.as_str()).cmp(&k))
                .is_ok()
        });
        found == self.include
    }
}

impl TransitLayer {
    // All stops on a pattern belong to its own feed. Taking just the
    // first separator preserves colons in the local stop and route IDs.
    pub(crate) fn route_key<'a>(&'a self, p: &'a Pattern) -> Option<(&'a str, &'a str)> {
        let scoped = self.stop_ids.get(*p.stops.first()? as usize)?;
        Some((scoped.split_once(':')?.0, &p.route_id))
    }

    /// One feed and local route ID per pattern in graph order.
    /// Inactive patterns and repeated IDs are included.
    pub fn route_keys(&self) -> impl Iterator<Item = (&str, &str)> {
        self.patterns.iter().filter_map(|p| self.route_key(p))
    }

    /// Scoped trip IDs in graph order, including inactive services.
    /// A frequency template contributes one key. Synthetic trips without
    /// IDs are omitted. No materialized index or time expansion is needed.
    pub fn trip_keys(&self) -> impl Iterator<Item = (&str, &str)> {
        self.patterns
            .iter()
            .filter_map(|p| Some((self.route_key(p)?.0, p)))
            .flat_map(|(feed, p)| {
                p.trips
                    .iter()
                    .filter(|t| !t.trip_id.is_empty())
                    .map(move |t| (feed, t.trip_id.as_ref()))
            })
    }

    /// Keep only these (feed, route_id) pairs. Requires 1..=256 distinct
    /// IDs with at least one pattern in this layer, active or inactive.
    pub fn include_routes(&self, keys: &[(&str, &str)]) -> Result<RouteSelection, String> {
        self.route_selection(keys, true)
    }

    /// Exclude these pairs. The same validation applies as for [Self::include_routes].
    pub fn exclude_routes(&self, keys: &[(&str, &str)]) -> Result<RouteSelection, String> {
        self.route_selection(keys, false)
    }

    fn route_selection(
        &self,
        keys: &[(&str, &str)],
        include: bool,
    ) -> Result<RouteSelection, String> {
        if !(1..=RouteSelection::MAX_KEYS).contains(&keys.len()) {
            return Err("route_filter requires 1..256 feed and route pairs".into());
        }
        let mut keys = keys.to_vec();
        if keys
            .iter()
            .any(|(feed, id)| feed.trim().is_empty() || id.trim().is_empty())
        {
            return Err("route_filter requires nonempty feed and route IDs".into());
        }
        keys.sort_unstable();
        if keys.windows(2).any(|p| p[0] == p[1]) {
            return Err("duplicate feed and route in route_filter".into());
        }
        let mut seen = vec![false; keys.len()];
        let mut left = keys.len();
        for key in self.route_keys() {
            let Ok(i) = keys.binary_search(&key) else {
                continue;
            };
            if !seen[i] {
                seen[i] = true;
                left -= 1;
                if left == 0 {
                    break;
                }
            }
        }
        if left != 0 {
            return Err("unknown feed or route in route_filter".into());
        }
        let keys = keys
            .into_iter()
            .map(|(f, r)| (f.to_owned(), r.to_owned()))
            .collect();
        Ok(RouteSelection { keys, include })
    }

    /// One decision per pattern for every search algorithm. Preserve the
    /// existing error for an unsupported GTFS route type, even if excluded.
    pub(crate) fn allowed_patterns(
        &self,
        active: &[bool],
        modes: &[TransitMode],
        routes: Option<&RouteSelection>,
    ) -> Result<Vec<bool>, String> {
        self.patterns
            .iter()
            .map(|p| {
                let m = route_type_mode(p.route_type)
                    .ok_or_else(|| format!("unsupported GTFS route_type {}", p.route_type))?;
                Ok(m.is_some_and(|m| modes.contains(&m))
                    && p.services.iter().any(|&s| active[s as usize])
                    && routes.is_none_or(|r| r.permits(self.route_key(p))))
            })
            .collect()
    }
}
