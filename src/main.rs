//! One newline-delimited request at a time. Never log locations or input payloads.
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use viafold::{Candidate, Engine, MatrixRequest, MatrixRow, RouteRequest};

const USAGE: &str = "Usage: viafold build INPUT_DIRECTORY NETWORK.viafold\n       viafold stream NETWORK.viafold < requests.ndjson";
const MAX_LINE: u64 = 1 << 20;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Info(Empty),
    Snap(viafold::SnapRequest),
    Timetable(viafold::TimetableRequest),
    Route(RouteRequest),
    Plan(Plan),
    Via(viafold::ViaRequest),
    Matrix(MatrixRequest),
    Reach(viafold::ReachRequest),
    Accessibility(viafold::AccessibilityRequest),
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
    Plan {
        candidates: Vec<Candidate>,
    },
    Snap {
        projections: Vec<Option<viafold::Projection>>,
    },
    Timetable {
        schedule: Option<viafold::Timetable<'a>>,
    },
    Reach(viafold::Reach),
    Via {
        trip: Option<viafold::Chain>,
    },
    Row(MatrixRow<'a>),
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
}

fn write(out: &mut impl Write, response: Response<'_>) -> io::Result<()> {
    serde_json::to_writer(&mut *out, &response)?;
    out.write_all(b"\n")
}

fn request(engine: &Engine, input: &[u8], out: &mut impl Write) -> io::Result<()> {
    // Parse errors may include attacker-controlled text, including coordinates.
    match serde_json::from_slice::<Request>(input) {
        Err(_) => write(
            out,
            Response::Error {
                message: "invalid request or unknown field",
            },
        ),
        Ok(Request::Via(q)) => match engine.via(&q) {
            Ok(trip) => write(out, Response::Via { trip }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Ok(Request::Reach(q)) => match engine.reach(&q) {
            Ok(r) => write(out, Response::Reach(r)),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Ok(Request::Snap(q)) => match engine.snap(&q) {
            Ok(projections) => write(out, Response::Snap { projections }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Ok(Request::Info(_)) => write(out, Response::Info(engine.info())),
        Ok(Request::Timetable(q)) => match engine.timetable(&q) {
            Ok(schedule) => write(out, Response::Timetable { schedule }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Ok(Request::Plan(q)) => match engine.plan(&q.query, q.max_options) {
            Ok(candidates) => write(out, Response::Plan { candidates }),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Ok(Request::Route(q)) => match engine.route(&q) {
            Ok(candidate) => write(
                out,
                Response::Route {
                    candidate: candidate.as_ref(),
                },
            ),
            Err(message) => write(out, Response::Error { message: &message }),
        },
        Ok(Request::Matrix(q)) => rows(out, |emit| engine.matrix(&q, |r| emit(Response::Row(r)))),
        Ok(Request::Accessibility(q)) => rows(out, |emit| {
            engine.accessibility(&q, |r| emit(Response::Score(r)))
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

fn stream(engine: &Engine, mut input: impl BufRead, mut out: impl Write) -> io::Result<()> {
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
                Response::Error {
                    message: "request exceeds 1 MiB",
                },
            )?;
        } else {
            request(engine, &line, &mut out)?;
        }
        out.flush()?;
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [cmd, dir, file] if cmd == "build" => {
            if Path::new(file).extension().is_none_or(|x| x != "viafold")
                || Path::new(file).try_exists().map_err(|e| e.to_string())?
            {
                return Err("choose a new output file ending in .viafold".into());
            }
            let engine = Engine::build(dir)?;
            for w in engine.warnings() {
                eprintln!("network warning: {w}");
            }
            engine.save_new(file)
        }
        [cmd, file] if cmd == "stream" => {
            let engine = Engine::load(file)?;
            stream(
                &engine,
                io::stdin().lock(),
                io::BufWriter::new(io::stdout().lock()),
            )
            .map_err(|e| e.to_string())
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
