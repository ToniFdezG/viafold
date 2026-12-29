use super::{Link, Paths, AREA_PARENT, INDOOR, MAPPED};
use crate::saved::io::{all_below, Read, Sink, Source};
use std::collections::HashSet;

impl Paths {
    pub(crate) fn save(&self, to: &mut Sink, stops: usize) {
        to.u64(self.profile as u64);
        let n = self.links.len();
        // Scenario-only stops have no static parent or boarding declaration.
        to.column(
            stops,
            (0..stops).map(|i| self.access.get(i).copied().unwrap_or_default()),
        );
        to.strings(n, self.links.iter().map(|p| p.id.as_str()));
        to.column(n, self.links.iter().map(|p| p.from));
        to.column(n, self.links.iter().map(|p| p.to));
        to.column(n, self.links.iter().map(|p| p.mode));
        to.bools(n, self.links.iter().map(|p| p.both));
        if self.legacy {
            to.column(n, self.links.iter().map(Link::length_mm));
        } else {
            to.column(n, self.links.iter().map(|p| p.length_m));
        }
        to.bools(n, self.links.iter().map(|p| p.measured));
        to.bools(n, self.links.iter().map(|p| p.timed));
        if !self.legacy {
            let lifts = || self.links.iter().filter(|p| p.mode == 5 && !p.timed);
            to.column(lifts().count(), lifts().map(|p| p.levels));
        }
        to.bools(n, self.links.iter().map(|p| p.slope_known));
        to.column(n, self.links.iter().map(|p| p.seconds));
        to.column(n, self.links.iter().map(|p| p.steps));
        to.column(n, self.links.iter().map(|p| p.slope));
        to.column(n, self.links.iter().map(|p| p.width));
        for d in 0..2 {
            to.strings(n, self.links.iter().map(|p| p.signs[d].as_str()));
        }
    }

    pub(crate) fn load(src: &mut Source, stops: &[String], legacy: bool) -> Read<Self> {
        let profile = match src.u64()? {
            0 => crate::AccessProfile::Standard,
            1 => crate::AccessProfile::StepFree,
            2 => crate::AccessProfile::Wheelchair,
            _ => return Err("invalid access profile".into()),
        };
        let access: Vec<u8> = src.vec_of(stops.len(), "station access")?;
        if access.iter().any(|&v| {
            v & 3 == 3
                || v & !(3 | AREA_PARENT | INDOOR | MAPPED | super::GENERIC | super::UNPLACED) != 0
        }) {
            return Err("invalid station access flags".into());
        }
        let mut paths = Paths {
            legacy,
            profile,
            access,
            ..Default::default()
        };
        let ids = src.strings_any("pathway identifiers")?;
        let n = ids.len();
        let from: Vec<u32> = src.vec_of(n, "path origins")?;
        let to: Vec<u32> = src.vec_of(n, "path destinations")?;
        all_below(&from, stops.len(), "path origins")?;
        all_below(&to, stops.len(), "path destinations")?;
        let mode = src.vec_of(n, "pathway modes")?;
        let both = src.bools(n, "pathway direction")?;
        let distances = if legacy {
            src.column::<i32>(n, "pathway lengths")?
                .iter()
                .map(|mm| f64::from(mm) / 1000.)
                .collect()
        } else {
            src.vec_of::<f64>(n, "pathway lengths")?
        };
        let measured = src.bools(n, "pathway length flags")?;
        let timed = src.bools(n, "pathway clocks")?;
        let mut levels = if legacy {
            None
        } else {
            let lifts = (0..n).filter(|&i| mode[i] == 5 && !timed[i]).count();
            Some(src.column::<f64>(lifts, "lift level spans")?.iter())
        };
        let slope_known = src.bools(n, "published pathway gradients")?;
        let seconds = src.vec_of(n, "pathway seconds")?;
        let steps = src.vec_of(n, "stairs")?;
        let slope = src.vec_of(n, "path slopes")?;
        let width = src.vec_of(n, "path widths")?;
        let forward = src.strings(n, "signage")?;
        let backward = src.strings(n, "reverse signage")?;
        let feed = |i: u32| stops[i as usize].split_once(':').map(|v| v.0);
        let mut seen = HashSet::new();
        for (i, key) in ids.iter().enumerate() {
            if feed(from[i]) != feed(to[i]) || (mode[i] != 0 && !seen.insert((feed(from[i]), key)))
            {
                return Err("invalid saved pathway namespace or duplicate key".into());
            }
        }
        for (i, ((id, a), b)) in ids.into_iter().zip(forward).zip(backward).enumerate() {
            paths.push(Link {
                id,
                from: from[i],
                to: to[i],
                mode: mode[i],
                both: both[i],
                length_m: distances[i],
                levels: if mode[i] == 5 && !timed[i] {
                    levels.as_mut().and_then(Iterator::next).unwrap_or(0.)
                } else {
                    0.
                },
                measured: measured[i],
                timed: timed[i],
                slope_known: slope_known[i],
                seconds: seconds[i],
                steps: steps[i],
                slope: slope[i],
                width: width[i],
                signs: [a, b],
            })?;
        }
        Ok(paths)
    }
}

// A checksum cannot detect an inconsistent graph written by a faulty
// compiler. Match the street-layer representation against the path table.
impl super::TransitLayer {
    pub(crate) fn check_station_edges(&self, net: &crate::StreetNetwork) -> Read<()> {
        use crate::street::flags::{fixed_seconds, ALLOWS_PEDESTRIAN, ALL_ALLOWS, LINK, PATHWAY};
        let profile = self.paths.profile;
        if profile != crate::AccessProfile::Standard {
            for p in &self.patterns {
                let vehicle_ok = p.trips.iter().all(|t| profile.permits(t.wheelchair));
                for (i, &stop) in p.stops.iter().enumerate() {
                    if (p.pickups[i] || p.dropoffs[i]) && (!vehicle_ok || !self.permits_call(stop))
                    {
                        return Err("boarding rules conflict with access profile".into());
                    }
                }
            }
        }
        if !self.has_station_edges() && !net.has_station_edges {
            return Ok(());
        }
        let mut seen = vec![false; self.paths.links.len()];
        for (pair, flags) in net.edge_flags.chunks_exact(2).enumerate() {
            if (flags[0] | flags[1]) & PATHWAY == 0 {
                continue;
            }
            let key = -1i64 - net.pair_way.get(pair);
            let (idx, link) = usize::try_from(key)
                .ok()
                .and_then(|i| self.paths.links.get(i).map(|p| (i, p)))
                .ok_or("unknown station connection")?;
            let expected = |flag: u32| {
                flag & PATHWAY != 0
                    && flag & ALL_ALLOWS == ALLOWS_PEDESTRIAN
                    && (flag & LINK != 0) == self.paths.area_parent(link.from)
                    && fixed_seconds(flag) == link.seconds
            };
            if seen[idx]
                || !self.paths.active(link, false)
                || !expected(flags[0])
                || if link.both {
                    !expected(flags[1])
                } else {
                    flags[1] & (ALL_ALLOWS | PATHWAY) != 0
                }
                || self.stop_vertex[link.from as usize] != net.pair_from[pair] as i32
                || self.stop_vertex[link.to as usize] != net.pair_to[pair] as i32
                || net.pair_length_mm[pair] != link.length_mm()
            {
                return Err("inconsistent station connection".into());
            }
            seen[idx] = true;
        }
        for (&present, link) in seen.iter().zip(&self.paths.links) {
            if !present
                && self.paths.active(link, false)
                && self.stop_vertex[link.from as usize] >= 0
                && self.stop_vertex[link.to as usize] >= 0
            {
                return Err("missing station connection".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{build_from_bytes, AccessProfile, BuildOptions};

    #[test]
    fn reject_an_inconsistent_station_street_pair_or_boarding_mask() {
        let opts = BuildOptions {
            profile: AccessProfile::Wheelchair,
            ..Default::default()
        };
        let net = build_from_bytes(
            include_bytes!("../../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "city.zip",
                include_bytes!("../../../../../tests/fixtures/pathways.zip"),
            )],
            &opts,
        )
        .unwrap();
        let layer = net.transit().unwrap();
        let mut streets = net.street().clone();
        let edge = streets
            .edge_flags
            .iter()
            .position(|&f| f & crate::street::flags::PATHWAY != 0)
            .unwrap();
        let pair = edge / 2;
        let mut ids = streets.pair_way.iter().collect::<Vec<_>>();
        let way = ids[pair];
        for value in [i64::MAX, i64::MIN, 0, -1_000_000] {
            ids[pair] = value;
            streets.pair_way = ids.clone().into();
            assert!(layer.check_station_edges(&streets).is_err());
        }
        ids[pair] = way;
        streets.pair_way = ids.into();
        streets.edge_flags[edge] ^= 1 << 16;
        assert!(layer.check_station_edges(&streets).is_err());
        streets.edge_flags[edge] ^= 1 << 16;
        streets.pair_length_mm[pair] += 1;
        assert!(layer.check_station_edges(&streets).is_err());
        let mut edited = layer.clone();
        let pattern = edited
            .patterns
            .iter_mut()
            .find(|p| p.trips.iter().any(|t| t.wheelchair == 2))
            .unwrap();
        std::sync::Arc::make_mut(&mut pattern.pickups)[0] = true;
        assert!(edited.check_station_edges(net.street()).is_err());
        assert!(layer.check_station_edges(net.street()).is_ok());
    }
}
