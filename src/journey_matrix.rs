//! Dense clocks under the detailed journey policy. No geometry or
//! percentile reduction. Each cell has explicit reachability and provenance.
use crate::{Coordinate, Engine, Limits, RoutePolicy, RouteRequest, TravelMode, location, search};
use serde::{Deserialize, Serialize};
pub use viafold_kernel::JourneyDuration;
use viafold_kernel::{
    CancelToken, JourneyOutcome, JourneyWindow, journey_durations, journey_times,
};

fn budget() -> usize {
    4096
}

/// An origin by destination matrix evaluated at several service seconds.
/// All times in a request denote departures or all denote arrival deadlines.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JourneyMatrixRequest {
    /// Transit or one street mode.
    #[serde(default)]
    pub mode: TravelMode,
    /// Date anchoring every clock, YYYYMMDD.
    pub date: u32,
    /// One to 64 service seconds. Order and duplicates are retained.
    pub at_s: Vec<u32>,
    /// Find the latest departure meeting each deadline.
    #[serde(default)]
    pub arrive_by: bool,
    /// Ordered WGS84 [longitude, latitude] departure points.
    pub origins: Vec<Coordinate>,
    /// Ordered WGS84 [longitude, latitude] arrival points.
    pub destinations: Vec<Coordinate>,
    /// The same event and street assumptions as a detailed route.
    #[serde(default)]
    pub policy: RoutePolicy,
    /// Permit and flag conditional or estimated events.
    #[serde(default)]
    pub allow_estimates: bool,
    /// Travel constraints and per-call concurrency.
    #[serde(default)]
    pub limits: Limits,
    /// Maximum result cells per batch across all clocks. Defaults to 4096.
    #[serde(default = "budget")]
    pub cell_budget: usize,
}

/// Compact counterpart of one route query. Durations use integer seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum JourneyCell {
    /// A feasible trip on the specified query clock.
    Found {
        /// Origin departure, including access time in the subsequent journey.
        departure_s: u32,
        /// Arrival after egress.
        arrival_s: u32,
        /// Door-to-door seconds, including any waiting.
        duration_s: u32,
        /// Seconds on foot, including access, transfers and egress.
        walking_s: u32,
        /// Vehicles boarded, excluding stay-seated changes.
        boardings: u32,
        /// The selected trip uses one or more qualified events.
        estimated: bool,
    },
    /// No feasible result under the requested travel and projection limits.
    Unreachable,
    /// Strict search failed and a search permitting estimates succeeded.
    EstimatesRequired,
}

impl From<JourneyOutcome> for JourneyCell {
    fn from(outcome: JourneyOutcome) -> Self {
        match outcome {
            JourneyOutcome::Unreachable => Self::Unreachable,
            JourneyOutcome::EstimatesRequired => Self::EstimatesRequired,
            JourneyOutcome::Found(t) => Self::Found {
                departure_s: t.departure_s as u32,
                arrival_s: t.arrival_s as u32,
                duration_s: (t.arrival_s - t.departure_s) as u32,
                walking_s: t.walking_s as u32,
                boardings: t.boardings,
                estimated: t.estimated,
            },
        }
    }
}

/// One row, valid during the sink callback. Indices start at zero.
#[derive(Debug, Serialize)]
pub struct JourneyRow<'a> {
    /// Index into the request's origins.
    pub origin: usize,
    /// Index into the request's clocks.
    pub sample: usize,
    /// Requested second on the service clock.
    pub at_s: u32,
    /// True for a latest-departure search.
    pub arrive_by: bool,
    /// One answer per destination in input order.
    pub cells: &'a [JourneyCell],
}

/// One duration per destination, valid during the sink callback.
///
/// JSON emits a nullable `duration_s` array and two lists of zero-based
/// destination indices. `estimated` qualifies a time. `estimates_required`
/// qualifies a null. Other nulls indicate unreachable destinations.
#[derive(Debug)]
pub struct DurationRow<'a> {
    /// Index into the request's origins.
    pub origin: usize,
    /// Index into the request's clocks.
    pub sample: usize,
    /// Requested second on the service clock.
    pub at_s: u32,
    /// True for a latest-departure search.
    pub arrive_by: bool,
    /// One tagged duration per destination in input order.
    pub cells: &'a [JourneyDuration],
}

impl Serialize for DurationRow<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        // Stream each array from the borrowed row without another result buffer.
        struct Series<I>(I);
        impl<I: Iterator + Clone> Serialize for Series<I>
        where
            I::Item: Serialize,
        {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_seq(self.0.clone())
            }
        }
        let seconds = self.cells.iter().map(|cell| match cell {
            JourneyDuration::Found { duration_s, .. } => Some(*duration_s),
            _ => None,
        });
        let estimated = self.cells.iter().enumerate().filter_map(|(i, cell)| {
            matches!(
                cell,
                JourneyDuration::Found {
                    estimated: true,
                    ..
                }
            )
            .then_some(i)
        });
        let required = self
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, cell)| (*cell == JourneyDuration::EstimatesRequired).then_some(i));
        let mut row = serializer.serialize_struct("DurationRow", 7)?;
        row.serialize_field("origin", &self.origin)?;
        row.serialize_field("sample", &self.sample)?;
        row.serialize_field("at_s", &self.at_s)?;
        row.serialize_field("arrive_by", &self.arrive_by)?;
        row.serialize_field("duration_s", &Series(seconds))?;
        row.serialize_field("estimated", &Series(estimated))?;
        row.serialize_field("estimates_required", &Series(required))?;
        row.end()
    }
}

impl JourneyMatrixRequest {
    pub(crate) fn check_axes(&self) -> Result<(), String> {
        let rows = self.origins.len();
        let columns = self.destinations.len();
        if !(1..=4096).contains(&rows)
            || !(1..=4096).contains(&columns)
            || !(1..=64).contains(&self.at_s.len())
        {
            return Err("expected 1..4096 points per axis and 1..64 service clocks".into());
        }
        Ok(())
    }

    fn dimensions(&self) -> Result<usize, String> {
        self.check_axes()?;
        let rows = self.origins.len();
        let width = self.destinations.len() * self.at_s.len();
        if !(width..=65536).contains(&self.cell_budget) || rows * width > 65536 {
            return Err("journey matrices require one origin across all clocks to fit cell_budget and at most 65536 cells per request".into());
        }
        Ok(width)
    }

    fn windows(&self) -> Result<Vec<JourneyWindow>, String> {
        self.at_s
            .iter()
            .map(|&at| {
                let (start_s, deadline_s) = search::window(at, self.arrive_by, &self.limits)?;
                Ok(JourneyWindow {
                    start_s,
                    deadline_s,
                    arrive_by: self.arrive_by,
                })
            })
            .collect()
    }

    fn reference(&self) -> RouteRequest {
        RouteRequest {
            mode: self.mode,
            date: self.date,
            at_s: self.at_s[0],
            arrive_by: self.arrive_by,
            origin: self.origins[0],
            destination: self.destinations[0],
            policy: self.policy.clone(),
            limits: self.limits.clone(),
            allow_estimates: self.allow_estimates,
        }
    }
}

type Point = (f64, f64);

/// Deduplicate exact projected inputs within one dispatch. A common street
/// split does not imply equal connectors or the same station entrance.
struct Axis {
    points: Vec<Point>,
    slots: Vec<Option<usize>>,
}

impl Axis {
    fn new(input: &[Option<Point>]) -> Self {
        let mut points = Vec::with_capacity(input.len());
        let mut seen = std::collections::HashMap::new();
        let slots = input
            .iter()
            .map(|point| {
                point.map(|p| {
                    let key = (p.0.to_bits(), p.1.to_bits());
                    *seen.entry(key).or_insert_with(|| {
                        points.push(p);
                        points.len() - 1
                    })
                })
            })
            .collect();
        Self { points, slots }
    }
}

/// Keep first occurrence order. At most 64 service windows can be present.
fn unique_windows(windows: &mut Vec<JourneyWindow>) -> Vec<usize> {
    let mut slots = Vec::with_capacity(windows.len());
    let mut kept = 0;
    for i in 0..windows.len() {
        let w = windows[i];
        let index = windows[..kept]
            .iter()
            .position(|&old| old == w)
            .unwrap_or_else(|| {
                windows[kept] = w;
                kept += 1;
                kept - 1
            });
        slots.push(index);
    }
    windows.truncate(kept);
    slots
}

/// Both dense clocks and sparse assignment use exactly the same network
/// snapshot, time budget, event eligibility and projection checks.
pub(crate) struct Prepared<'a> {
    _workers: crate::parallelism::Workers<'a>,
    pub(crate) network: crate::calendar::View<'a>,
    pub(crate) windows: Vec<JourneyWindow>,
    pub(crate) origins: Vec<Option<Point>>,
    pub(crate) destinations: Vec<Option<Point>>,
    pub(crate) params: viafold_kernel::TripOptionsParams,
}

impl JourneyMatrixRequest {
    pub(crate) fn prepare<'a>(
        &self,
        engine: &'a Engine,
        cancel: &CancelToken,
    ) -> Result<Prepared<'a>, String> {
        self.prepare_through(engine, cancel, 0)
    }

    /// A supply band can extend beyond the passenger duration budget.
    pub(crate) fn prepare_through<'a>(
        &self,
        engine: &'a Engine,
        cancel: &CancelToken,
        minimum_horizon: u32,
    ) -> Result<Prepared<'a>, String> {
        let q = self;
        q.mode.check(&q.limits)?;
        q.policy.check_walk(&engine.network, q.mode)?;
        let windows = q.windows()?;
        let through = windows
            .iter()
            .map(|w| w.deadline_s)
            .max()
            .unwrap_or_default();
        let network = engine.view(
            q.mode,
            q.date,
            &q.limits,
            (through as u32).max(minimum_horizon),
            cancel,
        )?;
        let (mut params, _) = search::parameters(&q.reference(), q.allow_estimates, 1)?;
        params.routes = network.routes.clone();
        params.cancel = cancel.clone();
        let points = |positions: &[Coordinate]| -> Result<Vec<Option<Point>>, String> {
            let v = positions
                .iter()
                .map(location)
                .collect::<Result<Vec<_>, _>>()?;
            let snaps = engine.projections(&v, q.mode)?;
            Ok(v.into_iter()
                .zip(snaps)
                .map(|(point, snap)| {
                    snap.filter(|s| q.limits.max_snap_m.is_none_or(|max| s.gap_m <= max))
                        .map(|_| point)
                })
                .collect())
        };
        let origins = points(&q.origins)?;
        let destinations = points(&q.destinations)?;
        let reservation = engine.parallelism.reserve(q.limits.threads);
        params.n_threads = reservation.count();
        Ok(Prepared {
            _workers: reservation,
            network,
            windows,
            origins,
            destinations,
            params,
        })
    }
}

impl Engine {
    /// Emit one row per origin and then per clock in input order. For
    /// arrival queries, report a latest departure on the same second grid
    /// as [route](Self::route). Stop on the first sink or search error.
    pub fn journey_matrix(
        &self,
        q: &JourneyMatrixRequest,
        emit: impl FnMut(JourneyRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.journey_matrix_with_cancel(q, &CancelToken::new(), emit)
    }

    /// As [journey_matrix](Self::journey_matrix), with cooperative
    /// cancellation during searches and between streamed rows. Discard
    /// incomplete output on error.
    pub fn journey_matrix_with_cancel(
        &self,
        q: &JourneyMatrixRequest,
        cancel: &CancelToken,
        mut emit: impl FnMut(JourneyRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.visit_journey_rows(
            q,
            cancel,
            JourneyCell::Unreachable,
            |p, from, to| journey_times(&p.network, from, to, &p.windows, &p.params),
            |origin, sample, cells| {
                emit(JourneyRow {
                    origin,
                    sample,
                    at_s: q.at_s[sample],
                    arrive_by: q.arrive_by,
                    cells,
                })
            },
        )
    }

    /// Like [journey_matrix](Self::journey_matrix), with only elapsed
    /// seconds and status. Retain the selected trip's estimate flag and
    /// distinguish strict misses from unreachable pairs. Each duration
    /// excludes unused time after actual arrival at a deadline.
    pub fn journey_durations(
        &self,
        q: &JourneyMatrixRequest,
        emit: impl FnMut(DurationRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.journey_durations_with_cancel(q, &CancelToken::new(), emit)
    }

    /// As [journey_durations](Self::journey_durations), with cooperative
    /// cancellation. Discard partial output on any search or sink error.
    pub fn journey_durations_with_cancel(
        &self,
        q: &JourneyMatrixRequest,
        cancel: &CancelToken,
        mut emit: impl FnMut(DurationRow<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.visit_journey_rows(
            q,
            cancel,
            JourneyDuration::Unreachable,
            |p, from, to| journey_durations(&p.network, from, to, &p.windows, &p.params),
            |origin, sample, cells| {
                emit(DurationRow {
                    origin,
                    sample,
                    at_s: q.at_s[sample],
                    arrive_by: q.arrive_by,
                    cells,
                })
            },
        )
    }

    // Keep projection, chunking, search order and scattering identical.
    // The kernel captures the requested payload before allocating result rows.
    fn visit_journey_rows<C: Copy, T: Copy + Into<C>>(
        &self,
        q: &JourneyMatrixRequest,
        cancel: &CancelToken,
        missing: C,
        query: impl Fn(
            &Prepared<'_>,
            &[Point],
            &[Point],
        ) -> Result<Vec<Vec<T>>, viafold_kernel::RouteError>,
        mut emit: impl FnMut(usize, usize, &[C]) -> Result<(), String>,
    ) -> Result<(), String> {
        crate::checkpoint(cancel)?;
        let width = q.dimensions()?;
        // Validate and budget the original axes before sharing any work.
        let mut prepared = q.prepare(self, cancel)?;
        let samples = unique_windows(&mut prepared.windows);
        let targets = Axis::new(&prepared.destinations);
        // Keep only one output row. Unprojectable columns stay missing.
        let mut cells = vec![missing; prepared.destinations.len()];
        let chunk_size = q.cell_budget / width;
        for (block, chunk) in prepared.origins.chunks(chunk_size).enumerate() {
            crate::checkpoint(cancel)?;
            let sources = Axis::new(chunk);
            let pairs = sources.points.len() * targets.points.len();
            let answers = if pairs == 0 {
                Vec::new()
            } else {
                // A contiguous destination run reuses bounds and predictions.
                // Drop both coordinate buffers before emitting any rows.
                let mut from = Vec::with_capacity(pairs);
                let mut to = Vec::with_capacity(pairs);
                for &point in &targets.points {
                    from.extend_from_slice(&sources.points);
                    to.resize(from.len(), point);
                }
                query(&prepared, &from, &to).map_err(|e| e.to_string())?
            };
            for (i, &source) in sources.slots.iter().enumerate() {
                let origin = block * chunk_size + i;
                if source.is_none() {
                    cells.fill(missing);
                }
                for (sample, &window) in samples.iter().enumerate() {
                    crate::checkpoint(cancel)?;
                    if let Some(row) = source {
                        for (cell, &slot) in cells.iter_mut().zip(&targets.slots) {
                            if let Some(column) = slot {
                                let pair = column * sources.points.len() + row;
                                *cell = answers[pair][window].into();
                            }
                        }
                    }
                    emit(origin, sample, &cells)?;
                }
            }
        }
        crate::checkpoint(cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viafold_kernel::{BuildOptions, build_from_bytes};

    #[test]
    fn search_each_projected_pair_once_per_distinct_window_in_a_block() {
        let engine = Engine::new(
            build_from_bytes(
                include_bytes!("../tests/fixtures/grid.osm.pbf"),
                &[(
                    "fixture.zip",
                    include_bytes!("../tests/fixtures/fixture.zip"),
                )],
                &BuildOptions::default(),
            )
            .unwrap(),
        )
        .unwrap();
        let mut q: JourneyMatrixRequest = serde_json::from_str(
            r#"{
            "date":20260715, "at_s":[30601,30600,30601,30600],
            "origins":[[-77.05,38.9],[0,0],[-77.05,38.9],[-77.04,38.905]],
            "destinations":[[-77.03,38.91],[-77.03,38.91],[0,0],[-77.04,38.905]],
            "cell_budget":64
        }"#,
        )
        .unwrap();
        for arrive_by in [false, true] {
            q.arrive_by = arrive_by;
            let mut rows = Vec::new();
            engine
                .visit_journey_rows(
                    &q,
                    &CancelToken::new(),
                    usize::MAX,
                    |p, from, to| {
                        assert_eq!(p.windows.len(), 2);
                        assert_eq!(from.len(), 4);
                        assert_eq!(to.len(), 4);
                        assert_eq!(from[0], from[2]);
                        assert_eq!(to[0], to[1]);
                        Ok((0usize..4)
                            .map(|pair| vec![pair * 2, pair * 2 + 1])
                            .collect())
                    },
                    |i, k, cells| {
                        assert_eq!((i, k), (rows.len() / 4, rows.len() % 4));
                        rows.push(cells.to_vec());
                        Ok(())
                    },
                )
                .unwrap();
            let missing = usize::MAX;
            assert_eq!(rows.len(), 16);
            assert_eq!(rows[0], [0, 0, missing, 4]);
            assert_eq!(rows[3], [1, 1, missing, 5]);
            assert_eq!(rows[4], [missing; 4]);
            assert_eq!(rows[8], rows[0]);
            assert_eq!(rows[15], [3, 3, missing, 7]);
        }
    }
}
