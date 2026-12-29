//! Bound the size of matrix results and keep individual departure draws independent.
use crate::{Coordinate, Engine, Limits, MatrixMode, location};
use serde::{Deserialize, Serialize};
use viafold_kernel::{
    RouteParams, StreetEngine, TransitBatch, TransitParams, street_travel_time_matrix,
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
    /// Departure windows and percentiles. Omit for a single P50.
    #[serde(default)]
    pub sampling: Sampling,
    /// Shared resource and travel constraints.
    #[serde(default)]
    pub limits: Limits,
}

/// A single borrowed percentile. Unreachable destinations are None, never a zero sentinel.
#[derive(Debug, Serialize)]
pub struct MatrixRow<'a> {
    /// Zero-based index of the requested departure.
    pub sample: usize,
    /// Seconds since midnight.
    pub departure_s: u32,
    /// Zero-based origin index.
    pub origin: usize,
    /// Selected percentile in 1..=99.
    pub percentile: i32,
    /// True if the network includes any frequency-based service.
    pub network_has_frequencies: bool,
    /// Integer minutes in destination order.
    pub minutes: &'a [Option<u32>],
}

/// Sampling of each transit departure window. A scheduled-only network
/// runs once per minute even when more frequency draws are requested.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Sampling {
    /// Number of departure instants, one minute apart.
    pub window_minutes: u32,
    /// Random frequency starts per minute in networks with headways.
    pub draws_per_minute: u32,
    /// Up to five unique percentiles. Results use ascending order.
    pub percentiles: Vec<i32>,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            window_minutes: 1,
            draws_per_minute: 1,
            percentiles: vec![50],
        }
    }
}

pub(crate) struct Analysis<'a> {
    _workers: crate::parallelism::Workers<'a>,
    pub(crate) view: crate::calendar::View<'a>,
    pub(crate) transit: TransitParams,
    pub(crate) street: RouteParams,
    pub(crate) frequencies: bool,
}

impl Analysis<'_> {
    pub(crate) fn batch<'a>(
        &'a self,
        request: &MatrixRequest,
        origins: &'a [(f64, f64)],
        destinations: &[(f64, f64)],
    ) -> Result<Option<TransitBatch<'a>>, String> {
        if request.mode != MatrixMode::Transit {
            return Ok(None);
        }
        let batch = TransitBatch::new(&self.view, origins, destinations, &self.transit)
            .map_err(|e| e.to_string())?;
        Ok(Some(if request.departures_s.len() > 1 {
            batch.reuse_access()
        } else {
            batch
        }))
    }
}

/// Service clocks shared by point matrices and a single reach surface.
pub(crate) struct Samples<'a> {
    pub date: u32,
    pub departures: &'a [u32],
    pub sampling: &'a Sampling,
}

impl Engine {
    pub(crate) fn analysis(
        &self,
        mode: MatrixMode,
        limits: &Limits,
        samples: Samples<'_>,
        workers: usize,
        cancel: &crate::CancelToken,
    ) -> Result<Analysis<'_>, String> {
        let Samples {
            date,
            departures,
            sampling,
        } = samples;
        mode.check(limits)?;
        if mode != MatrixMode::Transit
            && (departures.len() != 1 || *sampling != Sampling::default())
        {
            return Err("static streets require one timestamp and default sampling".into());
        }
        if !(1..=180).contains(&sampling.window_minutes)
            || !(1..=60).contains(&sampling.draws_per_minute)
        {
            return Err("require 1..180 minutes per window and 1..60 draws per minute".into());
        }
        let last = (sampling.window_minutes - 1) * 60;
        if departures.is_empty()
            || departures.len() > 1440
            || departures.iter().any(|&s| s >= limits.clock_end() - last)
        {
            return Err(
                "expected 1..1440 departure windows with all samples on the service day".into(),
            );
        }
        viafold_kernel::validate_percentiles(&sampling.percentiles).map_err(|e| e.to_string())?;
        let mut p = TransitParams::default();
        p.percentiles = sampling.percentiles.clone();
        p.percentiles.sort_unstable();
        if p.percentiles.windows(2).any(|x| x[0] == x[1]) {
            return Err("percentiles must be unique".into());
        }
        let through =
            departures.iter().copied().max().unwrap_or_default() + last + limits.trip_minutes * 60;
        let view = self.view(mode, date, limits, through, cancel)?;
        let layer = view.transit();
        let frequencies = layer.is_some_and(|l| l.has_frequencies());
        p.date = date;
        if mode == MatrixMode::Transit {
            p.transit_modes = limits.services()?;
            p.routes = view.routes.clone();
            // One i32 per stop and effective iteration, per concurrent origin.
            let draws = if frequencies {
                sampling.draws_per_minute
            } else {
                1
            };
            let iterations = (draws * sampling.window_minutes) as usize;
            let states = layer
                .map_or(0, |l| l.n_stops())
                .saturating_mul(iterations)
                .saturating_mul(workers.min(limits.threads));
            if states > 16_777_216 {
                return Err(
                    "reduce threads, sampling window or draws to fit the 64 MiB stop clock budget"
                        .into(),
                );
            }
        }
        p.departure_time = departures[0] as i32;
        p.time_window = sampling.window_minutes as i32;
        p.draws_per_minute = sampling.draws_per_minute as i32;
        p.seed = Some(limits.seed as i32);
        p.walk_speed = limits.walk_kmh;
        p.max_walk_time = limits.walk_minutes as i32;
        p.max_trip_duration = limits.trip_minutes as i32;
        p.max_rides = limits.rides as usize;
        // Validate the requested memory bound before sharing spare workers.
        let reservation = self.parallelism.reserve(limits.threads);
        p.n_threads = reservation.count();
        p.cancel = cancel.clone();
        let mut street = RouteParams::default();
        street.walk_speed = p.walk_speed;
        street.max_trip_duration = if mode == MatrixMode::Walk {
            p.max_walk_time
        } else {
            p.max_trip_duration
        };
        street.bike_speed = limits.bike_kmh;
        street.max_lts = limits.bike_max_lts.into();
        street.n_threads = p.n_threads;
        street.cancel = cancel.clone();
        // Avoid retaining a separate contraction hierarchy per walking speed.
        street.engine = StreetEngine::Search;
        Ok(Analysis {
            _workers: reservation,
            view,
            transit: p,
            street,
            frequencies,
        })
    }
}

pub(crate) struct Prepared<'a> {
    pub(crate) params: Analysis<'a>,
    pub(crate) origins: Vec<(f64, f64)>,
    pub(crate) destinations: Vec<(f64, f64)>,
    pub(crate) allowed_from: Option<Vec<bool>>,
    pub(crate) allowed_to: Option<Vec<bool>>,
    pub(crate) rows_per_chunk: usize,
}

impl Engine {
    pub(crate) fn prepare(
        &self,
        q: &MatrixRequest,
        columns: usize,
        cancel: &crate::CancelToken,
    ) -> Result<Prepared<'_>, String> {
        if q.origins.is_empty() || q.destinations.is_empty() {
            return Err("origins and destinations must be nonempty".into());
        }
        let width = columns.saturating_mul(q.sampling.percentiles.len());
        if width == 0 || q.cell_budget < width || q.cell_budget > 262_144 {
            return Err(
                "cell_budget must fit one row across percentiles and cannot exceed 262144".into(),
            );
        }
        let cells = q
            .origins
            .len()
            .saturating_mul(width.max(q.destinations.len()))
            .saturating_mul(q.departures_s.len());
        if cells > 16_000_000 || q.origins.len().max(q.destinations.len()) > 4096 {
            return Err("split requests above 4096 points per axis or 16 million cells".into());
        }
        let rows_per_chunk = q.cell_budget / width;
        let params = self.analysis(
            q.mode,
            &q.limits,
            Samples {
                date: q.date,
                departures: &q.departures_s,
                sampling: &q.sampling,
            },
            rows_per_chunk.min(q.origins.len()),
            cancel,
        )?;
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
        Ok(Prepared {
            params,
            origins,
            destinations,
            allowed_from,
            allowed_to,
            rows_per_chunk,
        })
    }

    /// Emit rows in departure, origin, then ascending percentile order.
    /// Stop immediately on sink failure. Discard a partial request on any error.
    pub fn matrix(
        &self,
        q: &MatrixRequest,
        emit: impl FnMut(MatrixRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.matrix_with_cancel(q, &crate::CancelToken::new(), emit)
    }

    /// As [matrix](Self::matrix), with cancellation during routing
    /// and between rows. Discard all rows if this returns an error.
    pub fn matrix_with_cancel(
        &self,
        q: &MatrixRequest,
        cancel: &crate::CancelToken,
        mut emit: impl FnMut(MatrixRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        crate::checkpoint(cancel)?;
        let Prepared {
            params,
            origins,
            destinations,
            allowed_from,
            allowed_to,
            rows_per_chunk,
        } = self.prepare(q, q.destinations.len(), cancel)?;
        let mut batch = params.batch(q, &origins, &destinations)?;
        let p = &params.transit;
        let np = p.percentiles.len();
        let mut column = Vec::new();
        for (sample, &departure_s) in q.departures_s.iter().enumerate() {
            for (chunk, points) in origins.chunks(rows_per_chunk).enumerate() {
                crate::checkpoint(cancel)?;
                let start = chunk * rows_per_chunk;
                let mut values = match &mut batch {
                    Some(b) => b
                        .matrix(departure_s as i32, start..start + points.len())
                        .map_err(|e| e.to_string())?
                        .into_vec(),
                    None => street_travel_time_matrix(
                        &params.view,
                        points,
                        &destinations,
                        q.mode.street(),
                        &params.street,
                    )
                    .map_err(|e| e.to_string())?
                    .into_vec(),
                };
                for (offset, row) in values.chunks_exact_mut(destinations.len() * np).enumerate() {
                    let origin = start + offset;
                    if allowed_from.as_ref().is_some_and(|a| !a[origin]) {
                        row.fill(None);
                    } else if let Some(cols) = &allowed_to {
                        for (v, &ok) in row.chunks_exact_mut(np).zip(cols) {
                            if !ok {
                                v.fill(None);
                            }
                        }
                    }
                    for (i, &percentile) in p.percentiles.iter().enumerate() {
                        let minutes: &[_] = if np == 1 {
                            row
                        } else {
                            // The kernel stores adjacent percentiles together per destination.
                            column.clear();
                            column.extend(row.iter().skip(i).step_by(np).copied());
                            &column
                        };
                        crate::checkpoint(cancel)?;
                        emit(MatrixRow {
                            sample,
                            departure_s,
                            origin,
                            percentile,
                            network_has_frequencies: params.frequencies,
                            minutes,
                        })?;
                    }
                }
            }
        }
        crate::checkpoint(cancel)
    }
}
