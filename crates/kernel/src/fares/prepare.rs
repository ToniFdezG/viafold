// Fare preparation adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Resolve a policy once for the requested transit layer.
use super::{
    numbers::{as_count, as_float, cents},
    validate::Keys,
    Discounts, FareCalculator, FareStructure, PatternPrice, TypeRule,
};
use crate::{CancelToken, RouteError, TransitLayer};

impl FareCalculator {
    /// `RuleBasedInRoutingFareCalculator(transitLayer, json)` with
    /// `loadFareInformation()`: the structure as Java reads it, every
    /// pattern's route resolved by its agency, route and optional feed.
    pub(crate) fn new(s: &FareStructure, layer: &TransitLayer) -> Result<Self, RouteError> {
        Self::prepare(s, layer, &CancelToken::new())
    }

    pub(crate) fn prepare(
        s: &FareStructure,
        layer: &TransitLayer,
        cancel: &CancelToken,
    ) -> Result<Self, RouteError> {
        let keys = s.check(cancel)?;
        keys.routes.check_feeds(layer, cancel)?;
        let max_discounted = as_count(s.max_discounted_transfers, "max_discounted_transfers")?;
        let allowance_min = as_count(s.transfer_time_allowance, "transfer_time_allowance")?;
        let cap_f = as_float(if s.fare_cap == f64::INFINITY {
            -1.0
        } else {
            s.fare_cap
        });
        let mut types = Vec::with_capacity(s.fares_per_type.len());
        let mut type_cents = Vec::with_capacity(s.fares_per_type.len());
        for (i, t) in s.fares_per_type.iter().enumerate() {
            cancel.check_every(i, 256)?;
            types.push(TypeRule {
                unlimited: t.unlimited_transfers,
                same_route: t.allow_same_route_transfer,
            });
            type_cents.push(cents(as_float(t.fare)));
        }
        let (patterns, full) = resolve_patterns(s, layer, &keys, &type_cents, cancel)?;
        let transfers = Discounts::build(
            types.len(),
            cancel,
            s.fares_per_transfer.iter().map(|t| {
                Ok((
                    keys.type_id(&t.first_leg)?,
                    keys.type_id(&t.second_leg)?,
                    cents(as_float(t.fare)),
                ))
            }),
        )?;
        drop(keys);
        let (max_allowance, comparison_scale) = bounds(&transfers, &type_cents, full, cancel)?;
        Ok(FareCalculator {
            max_allowance,
            comparison_scale,
            max_discounted,
            allowance_s: allowance_min.wrapping_mul(60),
            cap_positive: cap_f > 0.0,
            cap: cents(cap_f),
            types,
            transfers,
            patterns,
        })
    }
}

/// Resolve each used route once. Drop the per-route index before
/// allocating the transfer table.
fn resolve_patterns(
    policy: &FareStructure,
    layer: &TransitLayer,
    keys: &Keys<'_>,
    type_cents: &[i32],
    cancel: &CancelToken,
) -> Result<(Vec<PatternPrice>, i64), RouteError> {
    let mut routes = vec![None; policy.fares_per_route.len()];
    let mut patterns = Vec::with_capacity(layer.patterns.len());
    let mut full = 0i64;
    for index in 0..layer.patterns.len() {
        cancel.check_every(index, 256)?;
        let row = keys.routes.row(layer, index)?;
        let slot = &mut routes[row as usize];
        let (type_id, cents) = match *slot {
            Some(price) => price,
            None => {
                let route = &policy.fares_per_route[row as usize];
                let kind = keys.type_id(&route.fare_type)?;
                let price = if policy.fares_per_type[kind as usize].use_route_fare {
                    cents(as_float(route.route_fare))
                } else {
                    type_cents[kind as usize]
                };
                *slot = Some((kind, price));
                (kind, price)
            }
        };
        full = full.max(i64::from(cents).abs());
        patterns.push(PatternPrice {
            type_id,
            cents,
            row,
        });
    }
    Ok((patterns, full))
}

/// Only resolved discounts and used fares determine the overflow bound.
/// An overwritten price cannot affect which comparisons are safe.
fn bounds(
    transfers: &Discounts,
    type_cents: &[i32],
    mut full: i64,
    cancel: &CancelToken,
) -> Result<(Vec<i32>, i64), RouteError> {
    let mut max_allowance = vec![0; type_cents.len()];
    let mut transfer = 0i64;
    for (i, max) in max_allowance.iter_mut().enumerate() {
        cancel.check_every(i, 256)?;
        for (k, (j, price)) in transfers.outgoing(i).enumerate() {
            cancel.check_every(k + 1, 256)?;
            let (a, b) = (type_cents[i], type_cents[j]);
            *max = (*max).max(a.wrapping_add(b).wrapping_sub(price));
            full = full.max(i64::from(a).abs()).max(i64::from(b).abs());
            transfer = transfer.max(i64::from(price).abs());
        }
    }
    cancel.check()?;
    Ok((max_allowance, 2 * full + transfer))
}
