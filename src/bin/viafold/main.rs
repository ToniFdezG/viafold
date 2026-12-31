//! Command-line adapter. Never log query payloads.
mod diagnostic;
mod files;
mod help;
#[cfg(feature = "http")]
mod http;
mod live;
mod wire;

use diagnostic::CommandError;
use help::usage;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use viafold::Engine;

fn demo() -> Result<(), String> {
    use viafold::kernel::{BuildOptions, build_from_bytes};

    let mut options = BuildOptions::default();
    options.n_threads = 1;
    let network = build_from_bytes(
        include_bytes!("../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "fixture.zip",
            include_bytes!("../../../tests/fixtures/fixture.zip"),
        )],
        &options,
    )
    .map_err(|error| error.to_string())?;
    let graph = live::Graph::from(Engine::new(network)?);
    let requests = include_bytes!("../../../examples/transfer.ndjson");
    wire::stream(
        &graph,
        None,
        &requests[..],
        io::BufWriter::new(io::stdout().lock()),
    )
    .map_err(|_| "stream failed".to_owned())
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

fn run() -> Result<ExitCode, CommandError> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, flag] if flag == "--help" || flag == "-h" => {
            println!("{}", help::command(cmd)?);
            Ok(())
        }
        [cmd] if cmd == "demo" => demo(),
        [cmd, file] if cmd == "validate" => return validate(Path::new(file)).map_err(Into::into),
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
                return Err(usage().into());
            }
            files::once(Path::new(graph), Path::new(file), sources)?;
            Ok(())
        }
        [cmd, file, flags @ ..] if cmd == "stream" => {
            let (sources, remaining) = live::Sources::split(flags)?;
            let output = match remaining.as_slice() {
                [] => None,
                [key, dir] if key == "--output-dir" && Path::new(dir).is_dir() => {
                    Some(Path::new(dir))
                }
                _ => {
                    return Err(CommandError::Message(
                        "expected --output-dir with an existing directory".into(),
                    ));
                }
            };
            let engine = live::Graph::load(Path::new(file), sources)?;
            wire::stream(
                &engine,
                output,
                io::stdin().lock(),
                io::BufWriter::new(io::stdout().lock()),
            )
            .map_err(|_| diagnostic::INTERRUPTED)?;
            Ok(())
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
            http::serve(diagnostic::load(Path::new(file))?, sources, config)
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
        Err(error) => error.report(),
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
