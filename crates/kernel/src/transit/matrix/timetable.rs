// Adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! A query uses one timetable for every origin and fare cap.
//! Range RAPTOR reads trips in order. McRAPTOR scans across trips at
//! one stop. A new departure window reuses both the chosen layout
//! and the draw order. Only the range search filters by window.
use super::{weekday, Query, StopTimes, TransitLayer, TransitParams};
use crate::fares::{FareCalculator, FareStructure};
use crate::transit::mcraptor::{self, Dominance, DrawOut, McRaptor, McRequest};
use crate::transit::raptor::{self, Filtered, RaptorRequest};
use crate::RouteError;

/// What the fare path of a query needs: the calculator, the patterns
/// McRAPTOR may ride and the services running on the date.
pub(super) struct FareSetup {
    calc: FareCalculator,
    allowed: Vec<bool>,
    active: Vec<bool>,
    schedules: mcraptor::Schedules,
}

impl FareSetup {
    fn new(
        fs: &FareStructure,
        layer: &TransitLayer,
        active: Vec<bool>,
        allowed: Vec<bool>,
    ) -> Result<Self, RouteError> {
        let calc = FareCalculator::new(fs, layer)?;
        Ok(FareSetup {
            calc,
            schedules: mcraptor::Schedules::new(layer, &allowed, &active),
            allowed,
            active,
        })
    }
}

/// Only one of the two timetable layouts is ever read by a query.
pub(super) enum Timetable {
    Fast(Filtered),
    Fares(FareSetup),
}

impl Timetable {
    pub(super) fn new(layer: &TransitLayer, p: &TransitParams) -> Result<Self, RouteError> {
        let active = layer.active_services(p.date, weekday(p.date));
        let allowed = layer
            .allowed_patterns(&active, &p.transit_modes, p.routes.as_ref())
            .map_err(RouteError::Invalid)?;
        let mut timetable = if let Some(fs) = &p.fare_structure {
            raptor::check_fare_timetable(layer, &active, &allowed).map_err(RouteError::Invalid)?;
            Timetable::Fares(FareSetup::new(fs, layer, active, allowed)?)
        } else {
            Timetable::Fast(Filtered::new(layer, &active, &allowed).map_err(RouteError::Invalid)?)
        };
        timetable.restrict_window(
            layer,
            p.departure_time,
            p.time_window,
            p.max_trip_duration * 60,
        );
        Ok(timetable)
    }

    pub(super) fn restrict_window(
        &mut self,
        layer: &TransitLayer,
        start: i32,
        minutes: i32,
        max_s: i32,
    ) {
        if let Self::Fast(table) = self {
            table.restrict_window(layer, start, minutes, max_s);
        }
    }
}

impl Query<'_> {
    pub(super) fn route_transit(
        &self,
        origin: (f64, f64),
        access: &[(u32, i32)],
        max_fare: i32,
        stop_times: &mut StopTimes,
    ) -> Result<(), RouteError> {
        let (layer, p) = (self.layer, self.p);
        match &self.timetable {
            Timetable::Fares(f) => {
                // R5TravelTimeComputer with a fare calculator: McRAPTOR and
                // FareDominatingList, times collated per draw
                let req = McRequest {
                    from_time: self.departure,
                    to_time: self.departure + p.time_window * 60,
                    max_trip_s: self.max_t,
                    max_rides: p.max_rides,
                    suboptimal_minutes: 0,
                    max_fare,
                    monte_carlo_draws: p.time_window * p.draws_per_minute,
                    walk_mms: self.walk_mms_f,
                    seed: p.seed,
                    origin,
                };
                let mut router = McRaptor::new(
                    layer,
                    &self.data.transfers,
                    &f.allowed,
                    &f.active,
                    &f.schedules,
                    &req,
                    Dominance::Fare(&f.calc),
                    None,
                    McRaptor::departure_seed(p.seed, origin),
                );
                stop_times.reset(layer.stop_ids.len(), req.monte_carlo_draws.max(0) as usize);
                let mut k = 0;
                router
                    .route(access, &p.cancel, |_, out| {
                        if let DrawOut::Times(t) = out {
                            stop_times.set_iteration(k, t);
                            k += 1;
                        }
                    })
                    .map_err(RouteError::Invalid)?;
            }
            Timetable::Fast(table) => {
                let req = RaptorRequest {
                    from_time: self.departure,
                    time_window: p.time_window,
                    max_rides: p.max_rides,
                    max_duration: self.max_t,
                    walk_mms: self.walk_mms,
                    max_walk_min: p.max_walk_time,
                    monte_carlo_draws: p.time_window * p.draws_per_minute,
                    seed: p.seed,
                    origin,
                };
                raptor::route_stop_major(
                    layer,
                    &self.data.transfers,
                    table,
                    access,
                    &req,
                    &p.cancel,
                    stop_times,
                );
            }
        }
        Ok(())
    }
}
