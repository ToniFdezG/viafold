//! Bound the size of matrix results and keep individual departure draws independent.
use crate::{Coordinate, Engine, Limits, MatrixMode, location};
use serde::{Deserialize, Serialize};
use viafold_kernel::{
    RouteParams, StreetEngine, TransitParams, street_travel_time_matrix, transit_travel_time_matrix,
};

fn default_cells() -> usize {
    65_536
}

/// A rectangular matrix at one or more independent departure seconds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatrixRequest {
    /// Transit by default.
    #[serde(default)]
    pub mode: MatrixMode,
    /// GTFS service date YYYYMMDD.
    pub date: u32,
    /// Seconds since midnight. Order and duplicates are preserved.
    pub departures_s: Vec<u32>,
    /// Row points in WGS84 [longitude, latitude].
    pub origins: Vec<Coordinate>,
    /// Column points in WGS84 [longitude, latitude].
    pub destinations: Vec<Coordinate>,
    /// Bound for each returned matrix chunk, in cells. Excludes graph and scratch.
    #[serde(default = "default_cells")]
    pub cell_budget: usize,
    /// Shared resource and travel constraints.
    #[serde(default)]
    pub limits: Limits,
}

/// A borrowed P50 result. Unreachable destinations are None, never a zero sentinel.
#[derive(Debug, Serialize)]
pub struct MatrixRow<'a> {
    /// Zero-based index of the requested departure.
    pub sample: usize,
    /// Seconds since midnight.
    pub departure_s: u32,
    /// Zero-based origin index.
    pub origin: usize,
    /// True if the network includes any frequency-based service.
    pub network_has_frequencies: bool,
    /// Integer minutes in destination order. One draw per minute.
    pub minutes: &'a [Option<u32>],
}

impl Engine {
    /// Emit rows in departure-major order without materializing a time cube.
    /// Stop immediately on sink failure. Discard a partial request on any error.
    pub fn matrix(
        &self,
        q: &MatrixRequest,
        mut emit: impl FnMut(MatrixRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        q.mode.check(&q.limits)?;
        if q.mode == MatrixMode::Transit {
            self.check_service(q.date)?;
        } else {
            viafold_kernel::validate_date(q.date).map_err(|e| e.to_string())?;
            if q.departures_s.len() != 1 {
                return Err("a static street matrix requires one timestamp".into());
            }
        }
        if q.origins.is_empty() || q.destinations.is_empty() || q.departures_s.is_empty() {
            return Err("origins, destinations and departures_s must be nonempty".into());
        }
        if q.cell_budget < q.destinations.len() || q.cell_budget > 262_144 {
            return Err("cell_budget must fit one row and cannot exceed 262144".into());
        }
        if q.departures_s.len() > 1440 || q.departures_s.iter().any(|&s| s >= 86400) {
            return Err("expected at most 1440 departure times within the service day".into());
        }
        let cells = q
            .origins
            .len()
            .saturating_mul(q.destinations.len())
            .saturating_mul(q.departures_s.len());
        if cells > 16_000_000 || q.origins.len().max(q.destinations.len()) > 4096 {
            return Err("split requests above 4096 points per axis or 16 million cells".into());
        }
        let origins = q
            .origins
            .iter()
            .map(location)
            .collect::<Result<Vec<_>, _>>()?;
        let destinations = q
            .destinations
            .iter()
            .map(location)
            .collect::<Result<Vec<_>, _>>()?;
        let allowed_from = self.permitted(&origins, q.mode, &q.limits)?;
        let allowed_to = self.permitted(&destinations, q.mode, &q.limits)?;
        let network_has_frequencies = self.network.transit().is_some_and(|t| t.has_frequencies());
        let mut p = TransitParams::default();
        p.date = q.date;
        if q.mode == MatrixMode::Transit {
            p.transit_modes = q.limits.services()?;
        }
        p.time_window = 1;
        p.draws_per_minute = 1;
        p.percentiles = vec![50];
        p.seed = Some(q.limits.seed as i32);
        p.walk_speed = q.limits.walk_kmh;
        p.max_walk_time = q.limits.walk_minutes as i32;
        p.max_trip_duration = q.limits.trip_minutes as i32;
        p.max_rides = q.limits.rides as usize;
        p.n_threads = q.limits.threads;
        let mut walk = RouteParams::default();
        walk.walk_speed = p.walk_speed;
        walk.max_trip_duration = if q.mode == MatrixMode::Walk {
            p.max_walk_time
        } else {
            p.max_trip_duration
        };
        walk.bike_speed = q.limits.bike_kmh;
        walk.max_lts = q.limits.bike_max_lts.into();
        walk.n_threads = p.n_threads;
        // Avoid retaining a separate contraction hierarchy per walking speed.
        walk.engine = StreetEngine::Search;
        let rows_per_chunk = q.cell_budget / destinations.len();
        for (sample, &departure_s) in q.departures_s.iter().enumerate() {
            p.departure_time = departure_s as i32;
            for (chunk, points) in origins.chunks(rows_per_chunk).enumerate() {
                let mut values = match q.mode {
                    MatrixMode::Transit => {
                        transit_travel_time_matrix(&self.network, points, &destinations, &p)
                            .map_err(|e| e.to_string())?
                            .into_vec()
                    }
                    street => street_travel_time_matrix(
                        &self.network,
                        points,
                        &destinations,
                        street.street(),
                        &walk,
                    )
                    .map_err(|e| e.to_string())?
                    .into_vec(),
                };
                for (offset, minutes) in values.chunks_exact_mut(destinations.len()).enumerate() {
                    let origin = chunk * rows_per_chunk + offset;
                    if allowed_from.as_ref().is_some_and(|a| !a[origin]) {
                        minutes.fill(None);
                    } else if let Some(cols) = &allowed_to {
                        for (v, &ok) in minutes.iter_mut().zip(cols) {
                            if !ok {
                                *v = None;
                            }
                        }
                    }
                    emit(MatrixRow {
                        sample,
                        departure_s,
                        origin,
                        network_has_frequencies,
                        minutes,
                    })?;
                }
            }
        }
        Ok(())
    }
}
