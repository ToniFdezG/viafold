//! Shared request decoding, query dispatch and streaming response frames.
mod service;
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read, Write};
use viafold::{Candidate, Engine, MatrixRequest, MatrixRow, RouteRequest};

pub(super) const MAX_LINE: u64 = 1 << 20;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Info(Empty),
    Clock(viafold::ClockRequest),
    Alerts(Empty),
    Snap(viafold::SnapRequest),
    Stops(viafold::StopsRequest),
    Routes(viafold::RoutesRequest),
    StopAccess(viafold::StopAccessRequest),
    StopBoard(viafold::StopBoardRequest),
    Supply(viafold::SupplyRequest),
    Fleet(viafold::FleetRequest),
    Assign(viafold::AssignmentRequest),
    AssignFrequency(viafold::FrequencyAssignmentRequest),
    StationPath(viafold::StationRequest),
    Timetable(viafold::TimetableRequest),
    Route(RouteRequest),
    Plan(Plan),
    JourneyWindow(viafold::JourneyWindowRequest),
    Via(viafold::ViaRequest),
    Matrix(MatrixRequest),
    JourneyMatrix(viafold::JourneyMatrixRequest),
    JourneyDurations(viafold::JourneyMatrixRequest),
    Reach(viafold::ReachRequest),
    Accessibility(viafold::AccessibilityRequest),
    Facilities(viafold::FacilityRequest),
    Catchment(viafold::CatchmentRequest),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    query: RouteRequest,
    max_options: usize,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response<'a> {
    Info(viafold::Inventory<'a>),
    Clock(viafold::ServiceClock<'a>),
    Stops(viafold::Stops<'a>),
    Routes(viafold::Routes<'a>),
    StopAccess(viafold::StopAccess<'a>),
    StopBoard(viafold::StopBoard<'a>),
    Alerts {
        alerts: Vec<viafold::Advisory>,
    },
    Refresh {
        snapshots: &'a [viafold::SnapshotInfo],
    },
    JourneyWindow(viafold::JourneyWindowResult),
    Plan {
        candidates: Vec<Candidate>,
    },
    Snap {
        projections: Vec<Option<viafold::Projection>>,
    },
    StationPath {
        path: Option<viafold::StationPath>,
    },
    Timetable {
        schedule: Option<viafold::Timetable<'a>>,
    },
    Reach(viafold::Reach),
    Facilities(viafold::FacilityPlan),
    Catchment(viafold::Catchment),
    Via {
        trip: Option<viafold::Chain>,
    },
    Export(viafold::ExportSummary),
    SupplyRow(service::Supply<'a>),
    FleetRow(service::Fleet<'a>),
    AssignmentRow(viafold::AssignmentRow<'a>),
    #[serde(rename = "assignment_row")]
    FrequencyAssignmentRow(viafold::FrequencyAssignmentRow<'a>),
    Row(MatrixRow<'a>),
    JourneyRow(viafold::JourneyRow<'a>),
    DurationRow(viafold::DurationRow<'a>),
    Score(viafold::Score<'a>),
    End {
        rows: usize,
    },
    Route {
        candidate: Option<&'a Candidate>,
    },
    Error {
        message: &'a str,
    },
    #[serde(rename = "error")]
    Invalid {
        message: &'a str,
        #[serde(flatten)]
        advice: crate::diagnostic::Advice,
    },
}

fn write(out: &mut impl Write, response: Response<'_>) -> io::Result<()> {
    serde_json::to_writer(&mut *out, &response)?;
    out.write_all(b"\n")
}

/// Keep wire types private. Parse errors may include supplied data.
pub(super) struct Query(Request);

#[cfg(feature = "http")]
impl Query {
    pub(super) fn info() -> Self {
        Self(Request::Info(Empty {}))
    }
}

const INVALID: &str = "invalid request or unknown field";

pub(super) fn decode(input: &[u8]) -> Result<Query, &'static str> {
    serde_json::from_slice::<Request>(input)
        .map(Query)
        .map_err(|_| INVALID)
}

pub(super) fn dispatch(
    engine: &Engine,
    Query(request): Query,
    cancel: &viafold::CancelToken,
    out: &mut impl Write,
) -> io::Result<()> {
    match request {
        Request::Via(q) => match engine.via_with_cancel(&q, cancel) {
            Ok(trip) => write(out, Response::Via { trip }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Facilities(q) => match engine.facilities_with_cancel(&q, cancel) {
            Ok(plan) => write(out, Response::Facilities(plan)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Catchment(q) => match engine.catchment_with_cancel(&q, cancel) {
            Ok(result) => write(out, Response::Catchment(result)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Reach(q) => match engine.reach_with_cancel(&q, cancel) {
            Ok(r) => write(out, Response::Reach(r)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Clock(q) => match engine.clock_with_cancel(&q, cancel) {
            Ok(clock) => write(out, Response::Clock(clock)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Stops(q) => match engine.stops_with_cancel(&q, cancel) {
            Ok(stops) => write(out, Response::Stops(stops)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Routes(q) => match engine.routes_with_cancel(&q, cancel) {
            Ok(routes) => write(out, Response::Routes(routes)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::StopBoard(q) => match engine.stop_board_with_cancel(&q, cancel) {
            Ok(board) => write(out, Response::StopBoard(board)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::StopAccess(q) => match engine.stop_access_with_cancel(&q, cancel) {
            Ok(stops) => write(out, Response::StopAccess(stops)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Snap(q) => match engine.snap(&q) {
            Ok(projections) => write(out, Response::Snap { projections }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Info(_) => write(out, Response::Info(engine.info())),
        Request::Alerts(_) => match engine.alerts() {
            Ok(alerts) => write(out, Response::Alerts { alerts }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::StationPath(q) => match engine.station_path(&q) {
            Ok(path) => write(out, Response::StationPath { path }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Timetable(q) => match engine.timetable(&q) {
            Ok(schedule) => write(out, Response::Timetable { schedule }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::JourneyWindow(q) => match engine.journey_window_with_cancel(&q, cancel) {
            Ok(window) => write(out, Response::JourneyWindow(window)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Plan(q) => match engine.plan_with_cancel(&q.query, q.max_options, cancel) {
            Ok(candidates) => write(out, Response::Plan { candidates }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Route(q) => match engine.route_with_cancel(&q, cancel) {
            Ok(candidate) => write(
                out,
                Response::Route {
                    candidate: candidate.as_ref(),
                },
            ),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Request::Assign(q) => rows(out, |emit| {
            engine.assign_with_cancel(&q, cancel, |r| emit(Response::AssignmentRow(r)))
        }),
        Request::AssignFrequency(q) => rows(out, |emit| {
            engine.assign_frequency_with_cancel(&q, cancel, |r| {
                emit(Response::FrequencyAssignmentRow(r))
            })
        }),
        Request::Supply(q) => rows(out, |emit| service::supply(engine, &q, cancel, emit)),
        Request::Fleet(q) => rows(out, |emit| service::fleet(engine, &q, cancel, emit)),
        Request::Matrix(q) => rows(out, |emit| {
            engine.matrix_with_cancel(&q, cancel, |r| emit(Response::Row(r)))
        }),
        Request::JourneyMatrix(q) => rows(out, |emit| {
            engine.journey_matrix_with_cancel(&q, cancel, |r| emit(Response::JourneyRow(r)))
        }),
        Request::JourneyDurations(q) => rows(out, |emit| {
            engine.journey_durations_with_cancel(&q, cancel, |r| emit(Response::DurationRow(r)))
        }),
        Request::Accessibility(q) => rows(out, |emit| {
            engine.accessibility_with_cancel(&q, cancel, |r| emit(Response::Score(r)))
        }),
    }
}

fn rows(
    out: &mut impl Write,
    run: impl FnOnce(&mut dyn FnMut(Response<'_>) -> Result<(), String>) -> Result<(), String>,
) -> io::Result<()> {
    let mut rows = 0;
    let mut failure = None;
    let status = run(&mut |record| {
        if let Err(e) = write(out, record) {
            failure = Some(e);
            return Err("output unavailable".into());
        }
        rows += 1;
        Ok(())
    });
    if let Some(e) = failure {
        return Err(e);
    }
    match status {
        Ok(()) => write(out, Response::End { rows }),
        Err(message) => write(out, Response::Error { message: &message }),
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Control {
    Refresh(Empty),
}

fn handle(
    graph: &super::live::Graph,
    line: &[u8],
    output: Option<&std::path::Path>,
    out: &mut impl Write,
) -> io::Result<()> {
    let request = decode(line);
    if request.is_err() && serde_json::from_slice::<Control>(line).is_ok() {
        return match graph.refresh() {
            Ok(engine) => write(
                out,
                Response::Refresh {
                    snapshots: engine.snapshots(),
                },
            ),
            Err(message) => write(out, Response::Error { message: &message }),
        };
    }
    let engine = match graph.read() {
        Ok(view) => view,
        Err(message) => return write(out, Response::Error { message: &message }),
    };
    match request {
        Ok(q) => dispatch(&engine, q, &viafold::CancelToken::new(), out),
        Err(_)
            if let Some(dir) = output
                && let Some(job) = super::files::decode(line) =>
        {
            match super::files::local(&engine, job, dir) {
                Ok(done) => write(out, Response::Export(done)),
                Err(message) => write(out, Response::Error { message: &message }),
            }
        }
        Err(message) => write(
            out,
            Response::Invalid {
                message,
                advice: crate::diagnostic::INVALID,
            },
        ),
    }
}

pub(super) fn stream(
    engine: &super::live::Graph,
    output: Option<&std::path::Path>,
    mut input: impl BufRead,
    mut out: impl Write,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if size as u64 > MAX_LINE {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            write(
                &mut out,
                Response::Invalid {
                    message: "request exceeds 1 MiB",
                    advice: crate::diagnostic::INVALID,
                },
            )?;
        } else {
            handle(engine, &line, output, &mut out)?;
        }
        out.flush()?;
    }
}
