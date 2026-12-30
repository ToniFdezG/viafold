//! Command-line adapter. Never log query payloads.
mod files;
#[cfg(feature = "http")]
mod http;
mod live;
mod wire;

use std::io;
use std::path::Path;
use std::process::ExitCode;
use viafold::Engine;

fn usage() -> String {
    let parquet = if cfg!(feature = "parquet") {
        "\n       viafold export NETWORK.viafold TABLE.parquet < request.json"
    } else {
        ""
    };
    let server = if cfg!(feature = "http") {
        "
       viafold serve NETWORK.viafold [OPTIONS]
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
Use --refresh-s with --updates or --graphs to reload every 1 to 86400 seconds."
    } else {
        ""
    };
    format!(
        "Viafold {}

Usage: viafold validate FEED.zip
       viafold build INPUT_DIRECTORY NETWORK.viafold
           [--profile standard|step_free|wheelchair] [--pedestrian-boundaries] [--reuse]
       viafold stream NETWORK.viafold [--output-dir DIRECTORY] < requests.ndjson{parquet}
       viafold export NETWORK.viafold TABLE.csv < request.json{server}

When opening a graph, add --updates FEED YYYYMMDD FILE.pb (repeatable).
Use --max-age-s SECONDS for freshness checks.
See docs/protocol.md for request and response examples.",
        env!("CARGO_PKG_VERSION")
    )
}

struct Build {
    options: viafold::kernel::BuildOptions,
    reuse: bool,
}

fn build_options(flags: &[std::ffi::OsString]) -> Result<Build, String> {
    let mut options = viafold::kernel::BuildOptions::default();
    options.n_threads = 1;
    let mut profile = None;
    let mut reuse = false;
    let mut rest = flags;
    while !rest.is_empty() {
        match rest {
            [key, tail @ ..] if key == "--reuse" && !reuse => {
                reuse = true;
                rest = tail;
            }
            [key, name, tail @ ..] if key == "--profile" && profile.is_none() => {
                profile = Some(name.to_str().ok_or_else(usage)?.parse()?);
                rest = tail;
            }
            [key, tail @ ..]
                if key == "--pedestrian-boundaries" && !options.pedestrian_boundaries =>
            {
                options.pedestrian_boundaries = true;
                rest = tail;
            }
            _ => return Err(usage()),
        }
    }
    options.profile = profile.unwrap_or_default();
    Ok(Build { options, reuse })
}

fn build(dir: &Path, file: &Path, config: Build) -> Result<(), String> {
    use std::io::Write;
    if file.extension().is_none_or(|x| x != "viafold") {
        return Err("choose an output file ending in .viafold".into());
    }
    let report = |engine: &Engine| {
        for w in engine.warnings() {
            eprintln!("network warning: {w}");
        }
    };
    if config.reuse {
        let (engine, status) = Engine::build_cached(dir, file, &config.options)?;
        report(&engine);
        let mut out = io::stdout().lock();
        writeln!(out, "{}", serde_json::json!({"status":status})).map_err(|e| e.to_string())
    } else {
        if file.try_exists().map_err(|e| e.to_string())? {
            return Err("choose a new output file ending in .viafold".into());
        }
        let engine = Engine::build_with_options(dir, &config.options)?;
        report(&engine);
        engine.save_new(file)
    }
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, file] if cmd == "validate" => return validate(Path::new(file)),
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{}", usage());
            Ok(())
        }
        [cmd, dir, file, flags @ ..] if cmd == "build" => {
            build(Path::new(dir), Path::new(file), build_options(flags)?)
        }
        [cmd, graph, file, flags @ ..] if cmd == "export" => {
            let (sources, left) = live::Sources::split(flags)?;
            if !left.is_empty() {
                return Err(usage());
            }
            files::once(Path::new(graph), Path::new(file), sources)
        }
        [cmd, file, flags @ ..] if cmd == "stream" => {
            let (sources, remaining) = live::Sources::split(flags)?;
            let output = match remaining.as_slice() {
                [] => None,
                [key, dir] if key == "--output-dir" && Path::new(dir).is_dir() => {
                    Some(Path::new(dir))
                }
                _ => return Err("expected --output-dir with an existing directory".into()),
            };
            let engine = live::Graph::load(Path::new(file), sources)?;
            wire::stream(
                &engine,
                output,
                io::stdin().lock(),
                io::BufWriter::new(io::stdout().lock()),
            )
            .map_err(|e| e.to_string())
        }
        [cmd] if cmd == "--version" || cmd == "-V" => {
            println!("viafold {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        #[cfg(feature = "http")]
        [cmd, key, file, flags @ ..] if cmd == "serve" && key == "--graphs" => {
            http::serve_graphs(Path::new(file), http::Config::parse(flags)?)
        }
        #[cfg(feature = "http")]
        [cmd, file, flags @ ..] if cmd == "serve" && file != "--graphs" => {
            let (sources, remaining) = live::Sources::split(flags)?;
            let config = http::Config::parse(&remaining)?;
            http::serve(Engine::load(Path::new(file))?, sources, config)
        }
        _ => Err(usage()),
    }?;
    Ok(ExitCode::SUCCESS)
}

fn validate(path: &Path) -> Result<ExitCode, String> {
    use std::io::Write;
    let bytes = std::fs::read(path).map_err(|_| "cannot read GTFS archive".to_owned())?;
    let report = viafold::validate_gtfs(&bytes)?;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &report).map_err(|e| e.to_string())?;
    writeln!(out).map_err(|e| e.to_string())?;
    Ok(if report.high == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn help_lists_only_available_features() {
        let help = super::usage();
        assert!(help.contains("TABLE.csv"));
        assert!(help.contains("--max-age-s"));
        assert_eq!(help.contains("TABLE.parquet"), cfg!(feature = "parquet"));
        for option in [
            "viafold serve",
            "--graphs",
            "--max-connections",
            "--queue-timeout-ms",
            "--max-queued",
            "--connection-timeout-s",
            "--tcp-nodelay",
            "--shutdown-timeout-s",
            "--refresh-s",
        ] {
            assert_eq!(help.contains(option), cfg!(feature = "http"), "{option}");
        }
    }
}
