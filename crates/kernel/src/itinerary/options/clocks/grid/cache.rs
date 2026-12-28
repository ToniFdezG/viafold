//! One immutable set of walk clocks per network. The cache keeps
//! projections, never the caller's coordinates or the service times.
use super::{Arc, Column, Point, Row, Shared};
use crate::street::{link::find_split, Mode};
use crate::RouteError;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Policy {
    speed: u32,
    turns: bool,
    stairs: u64,
    rate: crate::transit::station::Rate,
    stop_limit: i32,
    direct_limit: i32,
    station_s: u16,
    use_links: bool,
}

impl Policy {
    pub(super) fn new(sh: &Shared, direct_limit: i32) -> Self {
        let req = sh.ip.req();
        Self {
            speed: req.walk.to_bits(),
            turns: req.walk_intersections,
            stairs: req.stairs_time_factor.to_bits(),
            rate: req.rate,
            stop_limit: sh.ip.stop_search_limit(Mode::Walk),
            direct_limit,
            station_s: sh.p.timing.subway_access_s,
            use_links: sh.p.timing.osm_boarding_links,
        }
    }
}

pub(super) struct Walks {
    pub(super) policy: Policy,
    pub(super) rows: Box<[Row]>,
    pub(super) columns: Box<[Column]>,
}

#[derive(Clone, Default)]
pub(in crate::itinerary::options) struct Recent(Arc<Mutex<Option<Arc<Walks>>>>);

impl Recent {
    pub(super) fn find(
        &self,
        sh: &Shared,
        policy: Policy,
        from: &[Point],
        to: &[Point],
    ) -> Result<Option<Arc<Walks>>, RouteError> {
        // Release the lock before projecting a single point.
        let saved = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(walks) = saved else { return Ok(None) };
        if policy != walks.policy
            || walks.rows.len() != from.len()
            || walks.columns.len() != to.len()
        {
            return Ok(None);
        }
        let mut scratch = Vec::new();
        let splits = walks
            .rows
            .iter()
            .map(|r| (r.split, r.entrance))
            .chain(walks.columns.iter().map(|c| (c.split, c.entrance)));
        for (&(lat, lon), (stored, entrance)) in from.iter().chain(to).zip(splits) {
            sh.p.cancel.check()?;
            if find_split(sh.net, lat, lon, Mode::Walk, &mut scratch) != stored
                || super::entrance(sh, (lat, lon)) != entrance
            {
                return Ok(None);
            }
        }
        Ok(Some(walks))
    }

    pub(super) fn keep(&self, walks: &Arc<Walks>) {
        let old = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(Arc::clone(walks));
        drop(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        build_from_bytes, journey_times, BuildOptions, JourneyWindow, TransitMode,
        TripOptionsParams,
    };

    #[test]
    fn projections_and_costs_control_reuse_but_equal_points_are_checked_per_call() {
        let net = build_from_bytes(
            include_bytes!("../../../../../../../tests/fixtures/grid.osm.pbf"),
            &[(
                "service",
                include_bytes!("../../../../../../../tests/fixtures/fixture.zip"),
            )],
            &BuildOptions::default(),
        )
        .unwrap();
        let bytes = net.to_bytes();
        let read = || {
            net.option_cache
                .grid
                .0
                .lock()
                .unwrap()
                .clone()
                .expect("prepared clocks")
        };
        let p = (38.90012345, -77.04965);
        let same_projection = (p.0 + 1e-12, p.1);
        let other = (38.905, -77.04);
        let origins = [p, other, p, other];
        let mut settings = TripOptionsParams {
            date: 20260715,
            max_walk_time: 5,
            max_rides: 2,
            n_threads: 1,
            transit_modes: vec![TransitMode::Bus],
            ..TripOptionsParams::default()
        };
        let request = |dest, params: &TripOptionsParams, deadline| {
            let w = JourneyWindow {
                start_s: 28500,
                deadline_s: 32100,
                arrive_by: deadline,
            };
            let ends = [dest, dest, other, other];
            let matrix = journey_times(&net, &origins, &ends, &[w], params).unwrap();
            for i in 0..ends.len() {
                let single =
                    journey_times(&net, &origins[i..=i], &ends[i..=i], &[w], params).unwrap();
                assert_eq!(single[0], matrix[i]);
            }
            matrix
        };
        let first = request(p, &settings, false);
        let saved = read();
        let shifted = request(same_projection, &settings, false);
        assert!(Arc::ptr_eq(&read(), &saved));
        assert_ne!(first[0], shifted[0]);
        settings.timing.allow_estimates = false;
        settings.timing.board_slack_s = 120;
        request(p, &settings, true);
        assert!(Arc::ptr_eq(&read(), &saved));
        let replace = |params: &TripOptionsParams, point| {
            let old = read();
            request(point, params, false);
            assert!(!Arc::ptr_eq(&read(), &old));
        };
        settings.timing.direct_walk_s = Some(120);
        replace(&settings, p);
        settings.timing.subway_access_s = 90;
        replace(&settings, p);
        settings.timing.osm_boarding_links = true;
        replace(&settings, p);
        settings.timing.walk_intersections = true;
        replace(&settings, p);
        settings.timing.stairs_time_factor = 1.5;
        replace(&settings, p);
        settings.walk_speed = 4.7;
        replace(&settings, p);
        settings.max_walk_time += 1;
        replace(&settings, p);
        replace(&settings, (38.91, -77.03));
        assert_eq!(bytes, net.to_bytes());
        let reload = crate::Network::from_bytes(&bytes).unwrap();
        assert!(reload.option_cache.grid.0.lock().unwrap().is_none());
    }
}
