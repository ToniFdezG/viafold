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
    let extra = if cfg!(feature = "http") {
        "\n       viafold serve NETWORK.viafold [--port PORT] [--workers N] [--routing-threads N] [--query-timeout-s SECONDS]\n\nServe listens on 127.0.0.1 only. Port defaults to 8787. Use 0 for an available port.\nSet 1 to 8 simultaneous queries per graph (default 1).\nRouting threads include the workers and default to available CPUs within the worker limits."
    } else {
        ""
    };
    format!(
        "Viafold {}\n\nUsage: viafold validate FEED.zip\n       viafold build INPUT_DIRECTORY NETWORK.viafold [--profile standard|step_free|wheelchair] [--pedestrian-boundaries] [--reuse]\n       viafold stream NETWORK.viafold [--output-dir DIRECTORY] < requests.ndjson\n       viafold export NETWORK.viafold TABLE.parquet < request.json\n       viafold export NETWORK.viafold TABLE.csv < request.json{extra}\n\nFor stream, serve and export, add --updates FEED YYYYMMDD FILE.pb (repeatable).\nUse --max-age-s SECONDS for freshness checks and serve --refresh-s SECONDS to reload.\nSee docs/protocol.md for request and response examples.",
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
        [cmd, file, flags @ ..] if cmd == "serve" => {
            let (sources, remaining) = live::Sources::split(flags)?;
            let config = http::Config::parse(&remaining)?;
            let base =
                Engine::load(Path::new(file))?.with_max_extra_threads(config.extra_threads());
            http::serve(live::Graph::with_sources(base, sources)?, config)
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
