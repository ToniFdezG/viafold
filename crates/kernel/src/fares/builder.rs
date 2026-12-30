// Starting prices adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Keep names separate from their display order and charge every
//! requested pair to the caller's budget before allocating the rows.
use super::{
    numbers::float_to_r, routes, FarePerRoute, FarePerTransfer, FarePerType, FareStructure,
};
use crate::jcompat::{bucket_order, string_hash};
use crate::transit::raptor::route_type_mode;
use crate::{RouteError, TransitLayer};
use std::collections::HashSet;

/// Which discounts to generate with a starting fare policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialTransfers {
    /// Start with no discounts. Add the directed rules that apply.
    None,
    /// Generate one joint price for every ordered pair of types.
    AllPairs {
        /// Maximum bytes for the transfer rows and the UTF-8 bytes of
        /// both name fields. Excludes allocator overhead, temporary
        /// indices, route rows and fare types.
        max_bytes: usize,
    },
}

impl Default for InitialTransfers {
    fn default() -> Self {
        Self::AllPairs {
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

fn mode_name(route_type: i32) -> Result<&'static str, RouteError> {
    match route_type_mode(route_type) {
        Some(Some(m)) => Ok(m.name()),
        Some(None) => Ok("AIR"),
        None => Err(RouteError::Invalid(format!(
            "unsupported GTFS route_type {route_type}"
        ))),
    }
}

pub(crate) fn setup_fare_structure(
    layer: &TransitLayer,
    base_fare: f64,
    by: &str,
) -> Result<FareStructure, RouteError> {
    build(layer, base_fare, by, InitialTransfers::default())
}

pub(crate) fn build(
    layer: &TransitLayer,
    base_fare: f64,
    by: &str,
    transfers: InitialTransfers,
) -> Result<FareStructure, RouteError> {
    let fare_f = base_fare as f32;
    if !fare_f.is_finite() {
        return Err(RouteError::Invalid(format!(
            "base_fare must be finite, got {base_fare}"
        )));
    }
    let fare = float_to_r(fare_f);
    let mut routes = Vec::with_capacity(layer.routes.len());
    for r in &layer.routes {
        let mode = mode_name(r.route_type)?;
        let fare_type = match by {
            "MODE" => Some(mode.to_string()),
            "AGENCY" | "AGENCY_ID" => r.agency_id.clone(),
            "AGENCY_NAME" => r.agency_name.clone(),
            _ => Some("GENERIC".to_string()),
        };
        routes.push(FarePerRoute {
            feed_id: None,
            agency_id: r.agency_id.clone(),
            agency_name: r.agency_name.clone(),
            route_id: Some(r.route_id.clone()),
            route_short_name: r.short_name.clone(),
            route_long_name: r.long_name.clone(),
            mode: Some(mode.to_string()),
            route_fare: fare,
            fare_type,
        });
    }
    routes::scope_collisions(layer, &mut routes)?;
    let types = fare_types(&routes, fare)?;
    let discounts = match transfers {
        InitialTransfers::None => Vec::new(),
        InitialTransfers::AllPairs { max_bytes } => all_pairs(&types, fare, max_bytes)?,
    };
    Ok(FareStructure {
        fares_per_type: types,
        fares_per_transfer: discounts,
        fares_per_route: routes,
        ..FareStructure::default()
    })
}

fn fare_types(routes: &[FarePerRoute], fare: f64) -> Result<Vec<FarePerType>, RouteError> {
    let mut seen = HashSet::new();
    let names: Vec<_> = routes
        .iter()
        .map(|r| r.fare_type.as_deref())
        .filter(|&key| seen.insert(key))
        .collect();
    let hashes: Vec<_> = names.iter().copied().map(string_hash).collect();
    let order = bucket_order(names.len(), |i| hashes[i]).map_err(RouteError::Invalid)?;
    Ok(order
        .into_iter()
        .map(|i| FarePerType {
            fare_type: names[i as usize].map(str::to_owned),
            fare,
            ..FarePerType::default()
        })
        .collect())
}

/// Each name occurs once on each side for every other type and itself.
fn transfer_bytes(types: &[FarePerType]) -> Option<usize> {
    let n = types.len();
    let names = types.iter().try_fold(0usize, |total, t| {
        total.checked_add(t.fare_type.as_ref().map_or(0, String::len))
    })?;
    let rows = n
        .checked_mul(n)?
        .checked_mul(size_of::<FarePerTransfer>())?;
    rows.checked_add(names.checked_mul(n)?.checked_mul(2)?)
}

/// A joined name used to provide both order and identity. Compute the
/// same display hash of 'first&second' from UTF-16 lengths and hashes,
/// without ever parsing a name or allocating a string per pair.
struct Name {
    hash: i32,
    factor: i32,
}

impl Name {
    fn new(t: &FarePerType) -> Self {
        let s = t.fare_type.as_deref().unwrap_or("null");
        Self {
            hash: string_hash(Some(s)),
            factor: s.encode_utf16().fold(1i32, |p, _| p.wrapping_mul(31)),
        }
    }

    fn pair(&self, second: &Self) -> i32 {
        self.hash
            .wrapping_mul(31)
            .wrapping_add(i32::from(b'&'))
            .wrapping_mul(second.factor)
            .wrapping_add(second.hash)
    }
}

fn all_pairs(
    types: &[FarePerType],
    fare: f64,
    max_bytes: usize,
) -> Result<Vec<FarePerTransfer>, RouteError> {
    if transfer_bytes(types).is_none_or(|bytes| bytes > max_bytes) {
        return Err(RouteError::Invalid(format!(
            "generating all transfer prices exceeds the {max_bytes} byte budget. Use InitialTransfers::None or raise max_bytes"
        )));
    }
    let n = types.len();
    let names: Vec<_> = types.iter().map(Name::new).collect();
    let order =
        bucket_order(n * n, |i| names[i / n].pair(&names[i % n])).map_err(RouteError::Invalid)?;
    Ok(order
        .into_iter()
        .map(|i| {
            let i = i as usize;
            FarePerTransfer {
                first_leg: types[i / n].fare_type.clone(),
                second_leg: types[i % n].fare_type.clone(),
                fare,
            }
        })
        .collect())
}
