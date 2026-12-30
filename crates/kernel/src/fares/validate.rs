// Policy checks adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Validate names, numbers and row identity once per prepared policy.
use super::{routes::RouteRules, FareStructure};
use crate::{CancelToken, RouteError};
use std::collections::HashMap;

pub(super) struct Keys<'a> {
    types: HashMap<&'a str, u32>,
    pub(super) routes: RouteRules<'a>,
}

impl Keys<'_> {
    pub(super) fn type_id(&self, t: &Option<String>) -> Result<u32, RouteError> {
        t.as_deref()
            .and_then(|name| self.types.get(name))
            .copied()
            .ok_or_else(|| {
                RouteError::Invalid(format!(
                    "fare type {:?} is not in fares_per_type",
                    t.as_deref().unwrap_or("NA")
                ))
            })
    }
}

fn invalid(message: String) -> RouteError {
    RouteError::Invalid(format!("fare_structure${message}"))
}

fn price(table: &str, row: usize, amount: f64) -> Result<(), RouteError> {
    if !amount.is_finite() || amount < 0.0 {
        return Err(invalid(format!(
            "{table} row {row}: fares must be finite and >= 0, got {amount}"
        )));
    }
    Ok(())
}

impl FareStructure {
    pub(crate) fn validate_for_request(&self, cancel: &CancelToken) -> Result<(), RouteError> {
        self.check(cancel).map(drop)
    }

    pub(super) fn check(&self, cancel: &CancelToken) -> Result<Keys<'_>, RouteError> {
        cancel.check()?;
        for (name, value) in [
            ("max_discounted_transfers", self.max_discounted_transfers),
            ("transfer_time_allowance", self.transfer_time_allowance),
            ("fare_cap", self.fare_cap),
        ] {
            if value.is_nan() || value < 0.0 {
                return Err(invalid(format!(
                    "{name} must be a number >= 0, got {value}"
                )));
            }
        }
        let mut types = HashMap::with_capacity(self.fares_per_type.len());
        for (i, t) in self.fares_per_type.iter().enumerate() {
            cancel.check_every(i, 256)?;
            let name = t
                .fare_type
                .as_deref()
                .ok_or_else(|| invalid(format!("fares_per_type row {}: type is missing", i + 1)))?;
            let id = u32::try_from(i).map_err(|_| invalid("too many fare types".into()))?;
            if types.insert(name, id).is_some() {
                return Err(invalid(format!(
                    "fares_per_type: type {name:?} is repeated"
                )));
            }
            price("fares_per_type", i + 1, t.fare)?;
        }
        let known = |table: &str, col: &str, row: usize, name: &Option<String>| match name {
            None => Err(invalid(format!("{table} row {row}: {col} is missing"))),
            Some(s) if !types.contains_key(s.as_str()) => Err(invalid(format!(
                "{table} row {row}: {col} {s:?} is not a type of fares_per_type"
            ))),
            _ => Ok(()),
        };
        for (i, t) in self.fares_per_transfer.iter().enumerate() {
            cancel.check_every(i, 256)?;
            known("fares_per_transfer", "first_leg", i + 1, &t.first_leg)?;
            known("fares_per_transfer", "second_leg", i + 1, &t.second_leg)?;
            price("fares_per_transfer", i + 1, t.fare)?;
        }
        let mut scoped = 0;
        for (i, r) in self.fares_per_route.iter().enumerate() {
            cancel.check_every(i, 256)?;
            scoped += usize::from(r.feed_id.is_some());
            let row = i + 1;
            if r.route_short_name.as_deref().is_none_or(str::is_empty)
                && r.route_long_name.as_deref().is_none_or(str::is_empty)
            {
                return Err(invalid(format!(
                    "fares_per_route row {row}: missing both route names"
                )));
            }
            for (col, value) in [("agency_name", &r.agency_name), ("mode", &r.mode)] {
                if value.is_none() {
                    return Err(invalid(format!(
                        "fares_per_route row {row}: {col} is missing"
                    )));
                }
            }
            price("fares_per_route", row, r.route_fare)?;
            known("fares_per_route", "fare_type", row, &r.fare_type)?;
        }
        let routes = RouteRules::build(&self.fares_per_route, scoped, cancel)?;
        cancel.check()?;
        Ok(Keys { types, routes })
    }
}
