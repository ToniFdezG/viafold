//! A single bounded timetable cache per engine revision. The base graph,
//! its street indices and singleton transfer table remain available.
use crate::clock::ServiceDay;
use crate::{Engine, Limits, TravelMode};
use chrono::{Datelike, Days};
use std::ops::Deref;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use viafold_kernel::{CalendarWindow, Network};

#[derive(Default)]
pub(super) struct Cache {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Default)]
struct State {
    current: Option<Entry>,
    building: bool,
}

struct Entry {
    anchor: u32,
    through: u32,
    window: Arc<CalendarWindow>,
}

#[cfg(test)]
#[path = "../tests/support/calendar.rs"]
mod tests;

impl Cache {
    /// At most one replacement is being built for this revision.
    /// Existing readers can use the current window throughout the build.
    fn get_or_build(
        &self,
        anchor: u32,
        through: u32,
        cancel: &crate::CancelToken,
        build: impl FnOnce() -> Result<CalendarWindow, String>,
    ) -> Result<Arc<CalendarWindow>, String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "calendar cache unavailable")?;
        loop {
            crate::checkpoint(cancel)?;
            if let Some(hit) = state
                .current
                .as_ref()
                .filter(|v| v.anchor == anchor && v.through >= through)
            {
                return Ok(hit.window.clone());
            }
            if !state.building {
                state.building = true;
                break;
            }
            // Token cancellation does not notify this condition variable.
            (state, _) = self
                .ready
                .wait_timeout(state, Duration::from_millis(5))
                .map_err(|_| "calendar cache unavailable")?;
        }
        drop(state);
        let reservation = Builder(self);
        let window = Arc::new(build()?);
        crate::checkpoint(cancel)?;
        let old = self
            .state
            .lock()
            .map_err(|_| "calendar cache unavailable")?
            .current
            .replace(Entry {
                anchor,
                through,
                window: window.clone(),
            });
        drop(reservation);
        // Releasing the last reference can free an entire timetable.
        drop(old);
        Ok(window)
    }
}

/// A failed, cancelled or unwinding builder also releases the next miss.
struct Builder<'a>(&'a Cache);

impl Drop for Builder<'_> {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .building = false;
        self.0.ready.notify_all();
    }
}

pub(crate) struct View<'a> {
    base: &'a Network,
    selected: Option<Arc<CalendarWindow>>,
    pub(crate) routes: Option<viafold_kernel::RouteSelection>,
}

impl Deref for View<'_> {
    type Target = Network;
    fn deref(&self) -> &Network {
        self.selected.as_ref().map_or(self.base, |w| w.network())
    }
}

impl View<'_> {
    pub(crate) fn source(&self, date: u32, pattern: u32) -> (u32, i32) {
        self.selected
            .as_ref()
            .map_or((date, 0), |w| w.source(pattern))
    }
}

pub(crate) fn origins(zone: &str, date: u32) -> Result<Vec<(u32, i32)>, String> {
    let day = ServiceDay::new(zone, date)?;
    let d = day.date;
    let mut result = Vec::new();
    // Two previous service days can overlap when a day lasts 23 hours.
    // Forward queries can reach hour 52 including a four-hour matrix horizon.
    for delta in [-3_i32, -2, -1, 1, 2, 3] {
        let span = Days::new(delta.unsigned_abs().into());
        let next = if delta < 0 {
            d.checked_sub_days(span)
        } else {
            d.checked_add_days(span)
        }
        .ok_or("adjacent day outside supported dates")?;
        if !(1..=9999).contains(&next.year()) {
            continue;
        }
        let key = next.year() as u32 * 10000 + next.month() * 100 + next.day();
        let offset = i32::try_from(day.origin_on(next)? - day.origin)
            .map_err(|_| "invalid adjacent calendar origin")?;
        if (-48 * 3600..52 * 3600).contains(&offset) {
            result.push((key, offset));
        }
    }
    Ok(result)
}

impl Engine {
    pub(crate) fn view(
        &self,
        mode: TravelMode,
        date: u32,
        limits: &Limits,
        through: u32,
        cancel: &crate::CancelToken,
    ) -> Result<View<'_>, String> {
        viafold_kernel::validate_date(date).map_err(|e| e.to_string())?;
        let mut view = View {
            base: &self.network,
            selected: None,
            routes: None,
        };
        if mode != TravelMode::Transit {
            return Ok(view);
        }
        if limits.adjacent_days {
            // Ordinary clocks and all normal matrix horizons share one view.
            // Longer extended requests grow it in four-hour increments.
            let step = 4 * 3600;
            let through = through.max(28 * 3600).div_ceil(step) * step;
            view.selected = Some(self.calendar.get_or_build(date, through, cancel, || {
                let layer = self.network.transit().ok_or("missing transit layer")?;
                let shifts = origins(layer.agency_timezone(), date)?;
                viafold_kernel::calendar_window_with_cancel(
                    &self.network,
                    date,
                    &shifts,
                    through as i32,
                    cancel,
                )
                .map_err(|e| e.to_string())
            })?);
        }

        let layer = view.transit().ok_or("missing transit layer")?;
        if layer
            .n_services_active_on(date)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Err("no active transit service on requested date".into());
        }
        view.routes = limits
            .route_filter
            .as_ref()
            .map(|f| f.resolve(layer))
            .transpose()?;
        Ok(view)
    }
}
