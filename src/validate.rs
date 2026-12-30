//! GTFS loader diagnostics without street compilation.
use serde::Serialize;
use viafold_kernel::{GtfsErrorPriority, gtfs_report};

/// One diagnostic. Identifiers, values and local paths are deliberately omitted.
#[derive(Debug, Serialize)]
pub struct FeedIssue {
    /// Logical table name, when the check belongs to a table.
    pub table: Option<String>,
    /// CSV record number, header at 1. Zero means the whole feed or table.
    pub line: i32,
    /// Schema column, if applicable.
    pub field: Option<String>,
    /// Stable error class from the GTFS loader.
    pub kind: &'static str,
    /// HIGH, MEDIUM, LOW or UNKNOWN.
    pub priority: &'static str,
}

/// Coverage of the bundled population estimate for valid stop positions.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct PopulationCoverage {
    /// Stops with data, including flagged stops.
    pub checked: usize,
    /// Checked stops in sparse cells.
    pub flagged: usize,
    /// Stops without data. These raise no population advisory.
    pub uncovered: usize,
}

/// Complete severity counts with a bounded sample. A zero high count is
/// necessary for loading, but a build performs additional consistency checks.
#[derive(Debug, Default, Serialize)]
pub struct FeedCheck {
    /// Loader errors that prevent compilation.
    pub high: usize,
    /// Medium priority errors.
    pub medium: usize,
    /// Low priority errors.
    pub low: usize,
    /// Errors with no priority.
    pub unknown: usize,
    /// The offline population check excludes invalid or absent positions.
    pub population: PopulationCoverage,
    /// At most 64 diagnostics in descending priority, then loader order.
    pub issues: Vec<FeedIssue>,
}

/// Inspect a trusted GTFS Schedule ZIP using the same loader as graph
/// compilation. The error indicates that no reliable report could be made.
/// This is not a full GTFS specification validator.
pub fn validate_gtfs(bytes: &[u8]) -> Result<FeedCheck, String> {
    use GtfsErrorPriority::{High, Low, Medium, Unknown};
    let feed = gtfs_report("feed.zip", bytes)
        .map_err(|_| "cannot inspect this GTFS archive".to_owned())?;
    let errors = feed.errors;
    let mut report = FeedCheck {
        population: PopulationCoverage {
            checked: feed.checked,
            flagged: feed.flagged,
            uncovered: feed.uncovered,
        },
        ..Default::default()
    };
    for issue in &errors {
        match issue.priority() {
            High => report.high += 1,
            Medium => report.medium += 1,
            Low => report.low += 1,
            Unknown => report.unknown += 1,
        }
    }
    for priority in [High, Medium, Low, Unknown] {
        for issue in errors
            .iter()
            .filter(|e| e.priority() == priority)
            .take(64 - report.issues.len())
        {
            report.issues.push(FeedIssue {
                table: issue.file().map(str::to_owned),
                line: issue.line(),
                field: issue.field().map(str::to_owned),
                kind: issue.error_type(),
                priority: priority.as_str(),
            });
        }
    }
    Ok(report)
}
