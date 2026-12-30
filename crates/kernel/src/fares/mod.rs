// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Transit fares: the fare structure (the object of
//! `setup_fare_structure()`, `read_fare_structure()` and
//! `write_fare_structure()`) and the rule-based fare calculator
//! (`RuleBasedInRoutingFareCalculator`), which R5's multi-criteria router
//! (McRAPTOR) calls for every state.
//!
//! A [`FareStructure`] holds the values as doubles, `Inf` included. The
//! calculator was written to receive them as JSON (`jsonlite::toJSON`,
//! four decimal places), from which Jackson reads the
//! fares into `float`s and the counts into `int`s, and the calculator works
//! in integer cents (`Math.round(fare * 100.0f)`); [`FareStructure`] goes
//! through the same conversions before routing, so that the same values
//! give the same fares.
//!
//! The calculator, the structure and its builder are translations to Rust,
//! by the authors credited in licenses/kernel, of r5r's Java classes `FareStructure`,
//! `FareStructureBuilder` and `RuleBasedInRoutingFareCalculator`
//! (Copyright (c) 2020 r5r contributors, MIT licence); see
//! `LICENSE-THIRD-PARTY`.

mod boarding;
pub(crate) mod builder;
mod discounts;
pub(crate) mod incremental;
mod numbers;
mod prepare;
mod routes;
#[cfg(test)]
mod tests;
mod validate;
pub(crate) mod zipio;

pub(crate) use builder::setup_fare_structure;
pub use builder::InitialTransfers;
pub use zipio::{read_fare_structure, write_fare_structure};

pub(crate) use self::boarding::{FareBounds, FareProgress, FareState};
use self::discounts::Discounts;
use crate::{CancelToken, RouteError};

/// One fare type of a [`FareStructure`] (a `fares_per_type` row).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FarePerType {
    /// The name of the type (the column `type`); `None` is R's `NA`.
    pub fare_type: Option<String>,
    /// Rides of this type after one of the same type are free and do not
    /// use up a discounted transfer.
    pub unlimited_transfers: bool,
    /// A discounted transfer between two rides of this type may be on the
    /// same route.
    pub allow_same_route_transfer: bool,
    /// The routes of this type cost their own `route_fare`; otherwise they
    /// cost the type's `fare`.
    pub use_route_fare: bool,
    /// The fare of the type.
    pub fare: f64,
}

/// A discounted transfer between two fare types (a
/// `fares_per_transfer` row): both rides together cost `fare`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FarePerTransfer {
    /// The fare type of the first ride (`None` is R's `NA`).
    pub first_leg: Option<String>,
    /// The fare type of the second ride.
    pub second_leg: Option<String>,
    /// The fare of the two rides together.
    pub fare: f64,
}

/// The fare type and fare of one GTFS route (a `fares_per_route` row).
/// Match local agency and route IDs exactly. For each pair, use one
/// shared row or one row per feed. A row is also the route identity
/// for same-route transfer discounts. Feed IDs must be nonempty,
/// unique in the graph and free of colons.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FarePerRoute {
    /// GTFS feed ID for this price. `None` shares the row across feeds.
    pub feed_id: Option<String>,
    /// Local GTFS agency ID.
    pub agency_id: Option<String>,
    /// Agency name for display.
    pub agency_name: Option<String>,
    /// Local GTFS route ID.
    pub route_id: Option<String>,
    /// Short display name. At least one of the two names is required.
    pub route_short_name: Option<String>,
    /// Long display name.
    pub route_long_name: Option<String>,
    /// Transit mode for display.
    pub mode: Option<String>,
    /// The route's own fare, used when its type has `use_route_fare`.
    pub route_fare: f64,
    /// The route's fare type, one of the `fares_per_type` types.
    pub fare_type: Option<String>,
}

/// A fare structure: how much each ride costs and which transfers are
/// discounted. Counts and minutes are doubles, `Inf` for no limit. Start
/// from [`setup_fare_structure`](crate::setup_fare_structure) or
/// [`read_fare_structure`] and change the fields.
///
/// The rules, as the fare calculator applies them:
/// the first ride costs its route's fare; each later ride costs the
/// transfer fare between the two types minus the fare of the previous ride
/// when a discounted transfer applies (a row of `fares_per_transfer` for
/// the two types, the boardings at most `transfer_time_allowance` minutes
/// apart, not the same route unless the type allows it, and fewer than
/// `max_discounted_transfers` discounts used so far), and its full fare
/// otherwise; a ride of the same type as the previous one is free when the
/// type has unlimited transfers. The total is capped at `fare_cap`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FareStructure {
    /// Most transfers with a discount (default 1; `Inf` is read as -1,
    /// with which no transfer is ever discounted).
    pub max_discounted_transfers: f64,
    /// Minutes between the boardings of a discounted transfer (default
    /// 120; `Inf` is read as -1, with which no transfer is ever discounted).
    pub transfer_time_allowance: f64,
    /// Highest total fare of a trip (`Inf`, the default, or 0: no cap).
    pub fare_cap: f64,
    #[allow(missing_docs)]
    pub fares_per_type: Vec<FarePerType>,
    #[allow(missing_docs)]
    pub fares_per_transfer: Vec<FarePerTransfer>,
    #[allow(missing_docs)]
    pub fares_per_route: Vec<FarePerRoute>,
    /// The `output_file` of the debug settings, kept for the file format
    /// (no debug file is written, whatever it says).
    pub debug_output_file: String,
    /// The `trip_info` of the debug settings, kept for the file format.
    pub debug_trip_info: String,
}

impl Default for FareStructure {
    /// An empty structure with the default global settings.
    fn default() -> Self {
        FareStructure {
            max_discounted_transfers: 1.0,
            transfer_time_allowance: 120.0,
            fare_cap: f64::INFINITY,
            fares_per_type: Vec::new(),
            fares_per_transfer: Vec::new(),
            fares_per_route: Vec::new(),
            debug_output_file: String::new(),
            debug_trip_info: "MODE".into(),
        }
    }
}

impl Default for FarePerType {
    fn default() -> Self {
        FarePerType {
            fare_type: None,
            unlimited_transfers: false,
            allow_same_route_transfer: false,
            use_route_fare: false,
            fare: 0.0,
        }
    }
}

impl Default for FarePerTransfer {
    fn default() -> Self {
        FarePerTransfer {
            first_leg: None,
            second_leg: None,
            fare: 0.0,
        }
    }
}

impl Default for FarePerRoute {
    fn default() -> Self {
        FarePerRoute {
            feed_id: None,
            agency_id: None,
            agency_name: None,
            route_id: None,
            route_short_name: None,
            route_long_name: None,
            mode: None,
            route_fare: 0.0,
            fare_type: None,
        }
    }
}

impl FareStructure {
    /// The checks on the values of a fare structure: counts,
    /// minutes and cap not negative (nor `NA`), fare types present and
    /// unique, fares finite and not negative, every transfer and route
    /// naming one of the types. Route keys must be unique and each route
    /// needs at least one display name.
    pub fn validate(&self) -> Result<(), RouteError> {
        self.validate_for_request(&CancelToken::new())
    }

    /// [`FareStructure::validate`], then the checks made as soon as a
    /// structure is given for a network (even for
    /// a street-only trip): its numbers as they are read (fares into
    /// 32-bit floats, counts into 32-bit integers), and a row of
    /// `fares_per_route` for the `agency_id` and `route_id` of every
    /// route the network's trip patterns run on. Scoped rows must name
    /// a known feed and cover every pattern of that pair in its own
    /// feed. For a network without public transport, the same as [`FareStructure::validate`].
    pub fn validate_for(&self, network: &crate::Network) -> Result<(), RouteError> {
        match network.transit() {
            Some(layer) => FareCalculator::new(self, layer).map(|_| ()),
            None => self.validate(),
        }
    }
}

/// The type table of the calculator.
#[derive(Debug, Clone)]
struct TypeRule {
    unlimited: bool,
    same_route: bool,
}

/// A pattern inherits the price and the transfer identity of its route.
#[derive(Clone, Copy, Debug)]
struct PatternPrice {
    type_id: u32,
    cents: i32,
    row: u32,
}

/// The `RuleBasedInRoutingFareCalculator` set up for a network: per
/// pattern its route's fare type, fare in cents and fare row.
#[derive(Debug, Clone)]
pub(crate) struct FareCalculator {
    max_discounted: i32,
    allowance_s: i32,
    cap_positive: bool,
    cap: i32,
    types: Vec<TypeRule>,
    transfers: Discounts,
    /// Largest possible change used by the comparison overflow check.
    comparison_scale: i64,
    patterns: Vec<PatternPrice>,
    /// Per fare type: the largest `first_full + second_full - fare` of the
    /// discounted transfers from it, at least 0 (the allowance value
    /// `fare` gives a trip whose last ride is of the type).
    max_allowance: Vec<i32>,
}

impl FareCalculator {
    fn full(&self, pattern: i32) -> i32 {
        self.patterns[pattern as usize].cents
    }

    fn type_of(&self, pattern: i32) -> u32 {
        self.patterns[pattern as usize].type_id
    }

    /// Shared price rows keep one route identity. Scoped rows distinguish feeds.
    fn same_route(&self, a: i32, b: i32) -> bool {
        self.patterns[a as usize].row == self.patterns[b as usize].row
    }

    /// `isTransferAllowed`.
    fn transfer_allowed(&self, a: i32, b: i32) -> bool {
        let (ta, tb) = (self.type_of(a), self.type_of(b));
        if ta != tb {
            return true;
        }
        if self.types[ta as usize].same_route {
            return true;
        }
        !self.same_route(a, b)
    }

    /// Whether the fares of trips of at most `rides` rides are far from the
    /// ends of an `i32`, so that what is paid less the value of the
    /// allowance (which R5's `FareDominatingList` compares) is the
    /// difference of the two numbers, not a wrapped one. Each ride changes
    /// what is paid by a full fare or by a transfer fare less a full fare,
    /// and the value of an allowance is at most two full fares, all at most
    /// `big` here; so `|paid| + |value| <= (rides + 2) * big`.
    pub(crate) fn exact_within(&self, rides: usize) -> bool {
        (rides as i64 + 2).saturating_mul(self.comparison_scale) < 1 << 30
    }
}
