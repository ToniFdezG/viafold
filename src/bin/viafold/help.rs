//! One source for the top-level synopsis and each command's help.
use std::ffi::OsStr;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MANUAL: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/"
);
const UPDATES: &str = "When opening a graph, add --updates FEED YYYYMMDD FILE.pb (repeatable).
Use --max-age-s SECONDS for freshness checks.";
const DEMO: &str =
    "Run viafold demo for an offline matrix and two journeys using synthetic inputs.";

struct Command {
    name: &'static str,
    syntax: &'static str,
    guide: &'static str,
    opens_graph: bool,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "demo",
        syntax: "",
        guide: "first-journey.md",
        opens_graph: false,
    },
    Command {
        name: "validate",
        syntax: " FEED.zip",
        guide: "installation.md#check-one-feed-before-building",
        opens_graph: false,
    },
    Command {
        name: "build",
        syntax: " INPUT_DIRECTORY NETWORK.viafold
           [--profile standard|step_free|wheelchair] [--pedestrian-boundaries] [--reuse]",
        guide: "installation.md#your-first-network",
        opens_graph: false,
    },
    Command {
        name: "stream",
        syntax: " NETWORK.viafold [--output-dir DIRECTORY] < requests.ndjson",
        guide: "protocol.md",
        opens_graph: true,
    },
    Command {
        name: "export",
        syntax: if cfg!(feature = "parquet") {
            " NETWORK.viafold TABLE.parquet < request.json
       viafold export NETWORK.viafold TABLE.csv < request.json"
        } else {
            " NETWORK.viafold TABLE.csv < request.json"
        },
        guide: "export.md",
        opens_graph: true,
    },
    #[cfg(feature = "http")]
    Command {
        name: "serve",
        syntax: " NETWORK.viafold [OPTIONS]
       viafold serve --graphs MANIFEST.json [OPTIONS]

Server options:
           [--port PORT] [--workers N]
           [--routing-threads N] [--queue-timeout-ms MS [--max-queued N]]
           [--query-timeout-s SECONDS]
           [--max-connections N] [--connection-timeout-s SECONDS]
           [--tcp-nodelay on|off]
           [--shutdown-timeout-s SECONDS] [--refresh-s SECONDS]

Serve listens on 127.0.0.1 only. The port defaults to 8787. Use 0 for an available port.
Use Viafold-Graph to select an ID with --graphs. Configure updates in the manifest.
Set 1 to 8 simultaneous queries across all graphs (default 1).
Routing threads include the workers and default to available CPUs within worker limits.
A queue timeout of 1 to 10000 ms enables waiting (default off).
Allow 1 to 65535 waiting requests in total (default one per worker).
A query timeout of 1 to 86400 seconds limits routing work (default off).
Set 1 to 65535 accepted connections (default 128). Each complete request header
and stalled socket write has 1 to 86400 seconds (default 120).
Request immediate TCP writes for small responses with --tcp-nodelay on (default off).
On shutdown allow 1 to 86400 seconds for active requests (default 30).
Use --refresh-s with --updates or --graphs to reload every 1 to 86400 seconds.",
        guide: "http.md",
        opens_graph: true,
    },
];

impl Command {
    fn synopsis(&self) -> String {
        format!("viafold {}{}", self.name, self.syntax)
    }
}

pub(super) fn usage() -> String {
    let list = COMMANDS
        .iter()
        .map(Command::synopsis)
        .collect::<Vec<_>>()
        .join("\n       ");
    format!("Viafold {VERSION}\n\nUsage: {list}\n\n{UPDATES}\n{DEMO}\nManual: {MANUAL}protocol.md")
}

pub(super) fn command(name: &OsStr) -> Result<String, String> {
    let spec = COMMANDS
        .iter()
        .find(|spec| name == spec.name)
        .ok_or_else(usage)?;
    let mut text = format!("Viafold {VERSION}\n\nUsage: {}\n", spec.synopsis());
    if spec.opens_graph {
        text.push_str(UPDATES);
        text.push('\n');
    }
    Ok(format!("{text}\n{DEMO}\nManual: {MANUAL}{}", spec.guide))
}
