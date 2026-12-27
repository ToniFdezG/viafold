//! Accessibility evidence applied consistently at graph compilation.
use super::labels::tag;

/// Walking and boarding restrictions on a graph. These describe what
/// the sources say, never an assurance of a barrier-free journey.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AccessProfile {
    /// Ordinary walking and published boarding rules.
    #[default]
    Standard = 0,
    /// Avoid tagged barriers, steps, escalators and known inaccessible
    /// calls and vehicles. Accept missing declarations.
    StepFree = 1,
    /// As for step-free travel, with positive GTFS accessibility
    /// declarations required at entrances, boarding, alighting and on trips.
    Wheelchair = 2,
}

impl AccessProfile {
    /// Stable name shared by the graph inventory, CLI and Python.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::StepFree => "step_free",
            Self::Wheelchair => "wheelchair",
        }
    }

    pub(crate) fn permits(self, code: u8) -> bool {
        match self {
            Self::Standard => true,
            Self::StepFree => code != 2,
            Self::Wheelchair => code == 1,
        }
    }
}

impl std::str::FromStr for AccessProfile {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "standard" => Ok(Self::Standard),
            "step_free" => Ok(Self::StepFree),
            "wheelchair" => Ok(Self::Wheelchair),
            _ => Err("profile must be standard, step_free or wheelchair"),
        }
    }
}

/// Preserve car and bicycle access separately. Unknown surfaces and slopes
/// do not imply either access or a barrier.
pub(super) fn obstruction(tags: &[(String, String)]) -> bool {
    matches!(tag(tags, "highway"), Some("steps"))
        || matches!(tag(tags, "wheelchair"), Some("no" | "limited"))
        || matches!(
            tag(tags, "barrier"),
            Some("turnstile" | "full-height_turnstile" | "stile" | "kissing_gate")
        )
        || matches!(tag(tags, "kerb"), Some("raised"))
}
