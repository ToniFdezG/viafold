use super::{CatalogueCursor, Filter, Key, Page};
use crate::{CancelToken, Engine, checkpoint};
use serde::{Deserialize, Serialize};
use viafold_kernel::{CataloguePattern, TransitMode};

/// Search graph routes, aggregating matching patterns by feed and route ID.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoutesRequest {
    /// Exact graph feed ID.
    pub feed: Option<String>,
    /// Exact local route ID. Requires a feed.
    pub id: Option<String>,
    /// Substring of route ID, short name or long name after Unicode lowercasing.
    pub text: Option<String>,
    /// Exact local stop ID. Requires a feed and a permitted stop event.
    pub stop: Option<String>,
    /// Include service running on this GTFS date, YYYYMMDD.
    pub date: Option<u32>,
    /// Uppercase Viafold transit mode as in a routing request.
    pub mode: Option<String>,
    /// Maximum page size, 1..=4096. Defaults to 100.
    pub max_results: Option<usize>,
    /// Exclusive cursor from the previous page.
    pub after: Option<CatalogueCursor>,
}

/// Each count covers only the patterns selected by the request.
/// A route may have several stop sequences or dated versions.
#[derive(Debug, Serialize)]
pub struct CatalogueRoute<'a> {
    pub feed: &'a str,
    pub id: &'a str,
    pub short_name: Option<&'a str>,
    pub long_name: Option<&'a str>,
    pub agency_id: Option<&'a str>,
    pub agency_name: Option<&'a str>,
    pub route_type: i32,
    /// Routing mode, absent for unclassified route types.
    pub mode: Option<&'static str>,
    pub patterns: usize,
    /// Vehicles with their own schedule, excluding frequency templates.
    pub scheduled_trips: usize,
    /// One per template regardless of the period count or exactness.
    pub frequency_templates: usize,
    /// A matching feed-local trip ID in graph order, when known.
    pub example_trip: Option<&'a str>,
}

impl<'a> From<CataloguePattern<'a>> for CatalogueRoute<'a> {
    fn from(p: CataloguePattern<'a>) -> Self {
        Self {
            feed: p.feed,
            id: p.route,
            short_name: p.short_name,
            long_name: p.long_name,
            agency_id: p.agency_id,
            agency_name: p.agency_name,
            route_type: p.route_type,
            mode: p.mode.map(TransitMode::name),
            patterns: 1,
            scheduled_trips: p.scheduled_trips,
            frequency_templates: p.frequency_templates,
            example_trip: (!p.example_trip.is_empty()).then_some(p.example_trip),
        }
    }
}

impl CatalogueRoute<'_> {
    fn add(&mut self, other: Self) {
        self.patterns += other.patterns;
        self.scheduled_trips += other.scheduled_trips;
        self.frequency_templates += other.frequency_templates;
        self.example_trip = self.example_trip.or(other.example_trip);
    }
}

/// One row per distinct scoped line, in feed and local ID order.
#[derive(Debug, Serialize)]
pub struct Routes<'a> {
    pub routes: Vec<CatalogueRoute<'a>>,
    /// None on the last page.
    pub next: Option<CatalogueCursor>,
}

impl Engine {
    /// Browse transit lines. A street-only graph has no catalogue.
    pub fn routes(&self, q: &RoutesRequest) -> Result<Routes<'_>, String> {
        self.routes_with_cancel(q, &CancelToken::new())
    }

    /// As [routes](Self::routes), with cooperative cancellation.
    pub fn routes_with_cancel(
        &self,
        q: &RoutesRequest,
        cancel: &CancelToken,
    ) -> Result<Routes<'_>, String> {
        checkpoint(cancel)?;
        let layer = self
            .network
            .transit()
            .ok_or("route catalogue requires a transit network")?;
        let mut page = Page::new(q.max_results)?;
        let mut filter = Filter::new(
            q.feed.as_deref(),
            q.id.as_deref(),
            q.stop.as_deref(),
            q.text.as_deref(),
            q.after.as_ref(),
        )?;
        let mode = q
            .mode
            .as_deref()
            .map(|name| TransitMode::from_name(name).ok_or("unknown transit mode"))
            .transpose()?;
        let catalogue = layer.catalogue(q.date, cancel).map_err(|e| e.to_string())?;
        let stop = q.feed.as_deref().zip(q.stop.as_deref());
        catalogue
            .visit_routes(stop, cancel, |p| {
                let key = Key(0.0, p.feed, p.route);
                if mode.is_some_and(|m| p.mode != Some(m))
                    || !filter.accepts(key, &[p.short_name, p.long_name])
                {
                    return;
                }
                page.keep(key, CatalogueRoute::from(p), CatalogueRoute::add);
            })
            .map_err(|e| e.to_string())?;
        filter.check_cursor()?;
        let (routes, next) = page.finish();
        checkpoint(cancel)?;
        Ok(Routes { routes, next })
    }
}
