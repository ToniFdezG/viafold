//! Command-line adapter. Never log query payloads.
#[cfg(feature = "http")]
mod http;
mod wire;

use std::io;
use std::path::Path;
use std::process::ExitCode;
use viafold::Engine;

fn usage() -> String {
    let extra = if cfg!(feature = "http") {
        "\n       viafold serve NETWORK.viafold [--port PORT] [--workers N]\n\nServe listens on 127.0.0.1 only. Port defaults to 8787. Use 0 for an available port.\nSet 1 to 8 simultaneous queries per graph (default 1)."
    } else {
        ""
    };
    format!(
        "Viafold {}\n\nUsage: viafold build INPUT_DIRECTORY NETWORK.viafold\n       viafold stream NETWORK.viafold < requests.ndjson{extra}\n\nSee docs/protocol.md for request and response examples.",
        env!("CARGO_PKG_VERSION")
    )
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{}", usage());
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
            wire::stream(
                &engine,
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
            let config = http::Config::parse(flags)?;
            http::serve(Engine::load(file)?, config)
        }
        _ => Err(usage()),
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
