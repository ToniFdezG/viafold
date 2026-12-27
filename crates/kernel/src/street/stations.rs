//! Build-only association of GTFS stops with metro boarding nodes.
//! An identifier and a small separation are evidence of a shared place,
//! never proof of a pedestrian path or of step-free access.
use crate::osm::pbf::Tags;
use crate::transit::layer::ellipsoidal_distance_m;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Stations(BTreeMap<String, Vec<(i64, f64, f64)>>);

pub(crate) fn metro(tags: &[(&str, &str)]) -> bool {
    tags.contains(&("railway", "station"))
        && (tags.contains(&("subway", "yes")) || tags.contains(&("station", "subway")))
        && tags
            .iter()
            .any(|&(k, v)| k == "ref" && !v.trim().is_empty())
}

impl Stations {
    pub(crate) fn add(&mut self, node: i64, lat: i32, lon: i32, tags: &Tags) {
        if node <= 0
            || tags.get("railway") != Some("station")
            || !(tags.get("subway") == Some("yes") || tags.get("station") == Some("subway"))
        {
            return;
        }
        if let Some(keys) = tags.get("ref") {
            for key in keys.split(';').map(str::trim).filter(|k| !k.is_empty()) {
                self.0.entry(key.to_string()).or_default().push((
                    node,
                    f64::from(lat) / 1e7,
                    f64::from(lon) / 1e7,
                ));
            }
        }
    }

    /// Avoid the nearest-name heuristic. Conflicting IDs or multiple
    /// eligible OSM nodes deliberately leave an association unresolved.
    pub(crate) fn matching(&self, id: &str, code: &str, lat: f64, lon: f64) -> i64 {
        if !(lat.is_finite() && lon.is_finite()) {
            return 0;
        }
        let mut matched = 0;
        for key in [id, code] {
            for &(node, y, x) in self.0.get(key).into_iter().flatten() {
                if ellipsoidal_distance_m(lat, lon, y, x) <= 250.0 {
                    if matched != 0 && matched != node {
                        return 0;
                    }
                    matched = node;
                }
            }
        }
        matched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_and_distant_codes_never_cancel_access_time() {
        let tags = Tags(vec![
            ("railway".into(), "station".into()),
            ("station".into(), "subway".into()),
            ("ref".into(), "M; 42".into()),
        ]);
        let mut refs = Stations::default();
        refs.add(33, 0, 0, &tags);
        assert_eq!(refs.matching("A", "42", 0.0, 0.0), 33);
        assert_eq!(refs.matching("A", "42", 0.0, 0.005), 0);
        assert_eq!(refs.matching("M", "42", 0.0, 0.0), 33);
        refs.add(34, 0, 100, &tags);
        assert_eq!(refs.matching("M", "42", 0.0, 0.0), 0);
        assert!(!metro(&[("railway", "station"), ("ref", "M")]));
    }
}
