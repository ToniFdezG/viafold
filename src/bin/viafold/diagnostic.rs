//! Stable advice for a caller. The text never comes from paths, graph
//! metadata, query payloads or operating system diagnostics.
use std::path::Path;
use std::process::ExitCode;
use viafold::{
    Engine,
    kernel::{Network, NetworkError, NetworkErrorKind},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(crate) struct Advice {
    #[serde(skip)]
    exit: u8,
    pub(crate) code: &'static str,
    pub(crate) recovery: &'static str,
}

pub(crate) const MISSING: Advice = Advice {
    exit: 10,
    code: "graph_missing",
    recovery: "Check the graph path or build the saved graph first.",
};

pub(crate) const UNREADABLE: Advice = Advice {
    exit: 13,
    code: "graph_unreadable",
    recovery: "Check the file, permissions and size limit. Use a verified graph copy.",
};

pub(crate) const INTERRUPTED: Advice = Advice {
    exit: 14,
    code: "engine_interrupted",
    recovery: "Discard partial output and reconnect before starting another request.",
};

pub(crate) const INVALID: Advice = Advice {
    exit: 15,
    code: "invalid_query",
    recovery: "Check the operation, fields, types and size of the request.",
};

pub(crate) fn graph(error: NetworkError) -> Advice {
    match error.kind() {
        NetworkErrorKind::NotFound => MISSING,
        NetworkErrorKind::GraphArchive => Advice {
            exit: 11,
            code: "graph_archive",
            recovery: "For GTFS, use viafold build with an OSM PBF and the ZIP, then open the saved graph.",
        },
        NetworkErrorKind::GraphVersion => Advice {
            exit: 12,
            code: "graph_version",
            recovery: "Use a compatible version or rebuild from the original inputs.",
        },
        _ => UNREADABLE,
    }
}

pub(super) fn load(path: &Path) -> Result<Engine, Advice> {
    let network = Network::load(path).map_err(graph)?;
    Engine::new(network).map_err(|_| UNREADABLE)
}

#[derive(Debug)]
pub(super) enum CommandError {
    Message(String),
    Known(Advice),
}

impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self::Message(message)
    }
}

impl From<Advice> for CommandError {
    fn from(advice: Advice) -> Self {
        Self::Known(advice)
    }
}

impl CommandError {
    pub(super) fn report(self) -> ExitCode {
        match self {
            Self::Message(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
            Self::Known(advice) => {
                eprintln!("{} {}", advice.code, advice.recovery);
                ExitCode::from(advice.exit)
            }
        }
    }
}
