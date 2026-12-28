//! A single bounded timetable cache per engine revision. The base graph,
//! its street indices and singleton transfer table remain available.
use crate::{Engine, Limits, TravelMode};
use chrono::{Datelike, Days, NaiveDate};
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use viafold_kernel::{CalendarWindow, Network};

#[derive(Default)]
pub(super) struct Cache(Mutex<Option<Entry>>);
struct Entry {
    anchor: u32,
    through: u32,
    window: Arc<CalendarWindow>,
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
    let d = NaiveDate::from_ymd_opt((date / 10000) as i32, date / 100 % 100, date % 100)
        .ok_or("invalid service date")?;
    let origin = crate::realtime::epoch(zone, date)?;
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
        let offset = i32::try_from(crate::realtime::epoch(zone, key)? - origin)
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
            let mut slot = self
                .calendar
                .0
                .lock()
                .map_err(|_| "calendar cache unavailable")?;
            if let Some(hit) = slot
                .as_ref()
                .filter(|v| v.anchor == date && v.through >= through)
            {
                view.selected = Some(hit.window.clone());
            } else {
                let layer = self.network.transit().ok_or("missing transit layer")?;
                let shifts = origins(layer.agency_timezone(), date)?;
                let window = Arc::new(
                    viafold_kernel::calendar_window(&self.network, date, &shifts, through as i32)
                        .map_err(|e| e.to_string())?,
                );
                view.selected = Some(window.clone());
                *slot = Some(Entry {
                    anchor: date,
                    through,
                    window,
                });
            }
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
