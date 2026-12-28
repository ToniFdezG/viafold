//! Directional pathway validation and missing-distance handling adapted from
//! the original timetable/station_access.rs.
//! Modified for Viafold. Apache-2.0. Original attribution in licenses/journeys/NOTICE.
//! Viafold keeps parallel links, scopes indices by feed and omits invented
//! shortcuts between platforms when a station declares its pathways.
use super::{Link, Paths, AREA_PARENT, INDOOR, MAPPED};
use crate::gtfs::feed::{Feed, Stop};
use crate::street::geom::haversine_m;
use std::collections::{BTreeMap, HashMap, HashSet};

fn millimetres(m: f64) -> Result<i32, String> {
    let value = (m * 1000.).round();
    if m.is_finite() && m >= 0. && value <= f64::from(i32::MAX) {
        Ok(value as i32)
    } else {
        Err("invalid pathway length".into())
    }
}

fn unplaced(s: &Stop) -> bool {
    matches!(s.location_type, 3 | 4) && s.lat.is_nan() && s.lon.is_nan()
}

// Only for the physical graph. Preserve the lack of a measured length
// separately, and never connect an unlocated node directly to a street.
fn span(a: &Stop, b: &Stop) -> Result<i32, String> {
    if unplaced(a) || unplaced(b) {
        return Ok(0);
    }
    millimetres(haversine_m(a.lat, a.lon, b.lat, b.lon))
}

impl Paths {
    pub(crate) fn valid_feed(feed: &Feed) -> bool {
        let stops: BTreeMap<_, _> = feed.stops.iter().map(|s| (s.stop_id.as_str(), s)).collect();
        let indices = stops
            .keys()
            .enumerate()
            .map(|(i, &s)| (s, i as u32))
            .collect();
        Paths::default().add(feed, &stops, &indices).is_ok()
    }

    pub(crate) fn add(
        &mut self,
        feed: &Feed,
        stops: &BTreeMap<&str, &Stop>,
        indices: &HashMap<&str, u32>,
    ) -> Result<(), String> {
        let mut mapped = HashSet::new();
        let mut linked = HashSet::new();
        let mut platforms = HashSet::new();
        let mut entrances: HashMap<&str, Vec<&Stop>> = HashMap::new();
        let mut ids = HashSet::new();
        for s in stops.values() {
            if !(0..=2).contains(&s.wheelchair_boarding)
                || !(-1..=1).contains(&s.stop_access)
                || s.stop_access != -1 && (s.location_type != 0 || s.parent_station.is_empty())
            {
                return Err("invalid wheelchair_boarding or stop_access".into());
            }
            if s.location_type == 2 {
                entrances.entry(&s.parent_station).or_default().push(s);
            }
            if s.location_type == 4 {
                platforms.insert(s.parent_station.as_str());
            }
        }
        let parent = |s: &Stop| stops.get(s.parent_station.as_str()).copied();
        let station = |s: &Stop| {
            let at = if s.location_type == 4 {
                parent(s)
            } else {
                Some(s)
            };
            at.and_then(|v| {
                if v.location_type == 1 {
                    stops.get(v.stop_id.as_str()).copied()
                } else {
                    parent(v)
                }
            })
            .filter(|v| v.location_type == 1)
        };
        let idx = |s: &Stop| indices[&s.stop_id.as_str()];
        for p in &feed.pathways {
            if p.id.is_empty()
                || !ids.insert(p.id.as_str())
                || !(1..=7).contains(&p.mode)
                || !matches!(p.both, 0 | 1)
                || p.mode == 7 && p.both == 1
                || p.time.is_some_and(|t| t <= 0)
                || p.steps == Some(0)
                || p.width.is_some_and(|w| w <= 0.)
            {
                return Err("invalid or duplicate pathways.txt row".into());
            }
            let endpoint = |name: &str| {
                stops
                    .get(name)
                    .copied()
                    .filter(|s| {
                        matches!(s.location_type, 0 | 2..=4)
                            && s.stop_access != 1
                            && !platforms.contains(name)
                    })
                    .ok_or("invalid pathway endpoint")
            };
            let a = endpoint(&p.from)?;
            let b = endpoint(&p.to)?;
            for stop in [a, b] {
                linked.insert(idx(stop));
                if let Some(root) = station(stop) {
                    mapped.insert(idx(root));
                } else if !stop.parent_station.is_empty() || stop.location_type != 0 {
                    return Err("missing parent station for pathway endpoint".into());
                }
            }
            let length_mm = match p.length {
                Some(m) => millimetres(m)?,
                None => span(a, b)?,
            };
            // Without a supplied time or horizontal length, use one second
            // per stair or the same positive minimum as a stop connector at
            // a gate. These estimates are never labeled as operator clocks.
            let seconds = match (p.time, p.mode, p.length) {
                (Some(t), _, _) => t,
                (None, 2, None) => p.steps.unwrap_or_default().saturating_abs(),
                (None, 6 | 7, None) if length_mm == 0 => 1,
                _ => 0,
            };
            self.push(Link {
                id: p.id.clone(),
                from: idx(a),
                to: idx(b),
                mode: p.mode as u8,
                both: p.both != 0,
                length_m: p.length.unwrap_or(f64::from(length_mm) / 1000.),
                // The comparison model resolves levels on regular stops.
                // Do not infer the level of an entrance or an indoor node.
                levels: if p.mode == 5
                    && p.time.is_none()
                    && a.location_type == 0
                    && b.location_type == 0
                {
                    a.level.zip(b.level).map_or(0., |(x, y)| (x - y).abs())
                } else {
                    0.
                },
                measured: p.length.is_some(),
                timed: p.time.is_some(),
                slope_known: p.slope.is_some(),
                seconds,
                steps: p.steps.unwrap_or_default(),
                slope: p.slope.unwrap_or_default(),
                width: p.width.unwrap_or_default(),
                signs: p.signs.clone(),
            })?;
        }

        // Do not turn a platform into a shortcut between boarding areas.
        // Area links are terminal connectors in both routing directions.
        let mut implicit = 0usize;
        for s in stops.values().copied() {
            let root = station(s);
            let declared =
                root.is_some_and(|r| mapped.contains(&idx(r))) || linked.contains(&idx(s));
            let chair = [Some(s), parent(s), root]
                .into_iter()
                .flatten()
                .find_map(|s| (s.wheelchair_boarding != 0).then_some(s.wheelchair_boarding))
                .unwrap_or_default();
            let mut flags = chair as u8;
            if unplaced(s) {
                flags |= super::UNPLACED | INDOOR;
            }
            if s.location_type == 3 {
                flags |= super::GENERIC;
            }
            let is_parent = platforms.contains(s.stop_id.as_str());
            if declared {
                flags |= MAPPED;
            }
            if is_parent && declared {
                flags |= AREA_PARENT;
            }
            if (declared && s.location_type != 2 && s.stop_access != 1) || s.stop_access == 0 {
                flags |= INDOOR;
            }
            self.access.push(flags);

            let mut connect = |entry: &Stop| -> Result<(), String> {
                implicit += 1;
                if implicit > stops.len().saturating_mul(16) {
                    return Err("too many inferred station connections".into());
                }
                self.push(Link {
                    id: String::new(),
                    from: idx(entry),
                    to: idx(s),
                    mode: 0,
                    both: true,
                    length_m: f64::from(span(entry, s)?) / 1000.,
                    levels: 0.,
                    measured: false,
                    timed: false,
                    slope_known: false,
                    seconds: 0,
                    steps: 0,
                    slope: 0.,
                    width: 0.,
                    signs: Default::default(),
                })
            };
            if declared && s.location_type == 4 {
                let p = parent(s)
                    .filter(|v| v.location_type == 0)
                    .ok_or("boarding area lacks a platform")?;
                connect(p)?;
            } else if s.stop_access == 0 && !declared {
                let root = root.ok_or("stop_access requires a station")?;
                if let Some(entries) = entrances.get(root.stop_id.as_str()) {
                    for &e in entries {
                        connect(e)?;
                    }
                } else {
                    connect(root)?;
                }
            }
        }
        Ok(())
    }
}
