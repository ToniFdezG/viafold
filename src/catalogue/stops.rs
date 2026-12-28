use super::{CatalogueCursor, Filter, Key, Page, spatial::Area};
use crate::{CancelToken, Coordinate, Engine, checkpoint};
use serde::{Deserialize, Serialize};

/// Straight-line proximity. This does not test the walk to the stop.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Near {
    /// WGS84 longitude, latitude.
    pub point: Coordinate,
    /// Inclusive great-circle radius in metres. Zero is valid.
    pub radius_m: f64,
}

/// Search the locations of stops.txt with optional service and area filters.
/// Combine filters by intersection. Use a single snapshot for every page.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StopsRequest {
    /// Exact graph feed ID.
    pub feed: Option<String>,
    /// Exact local stop ID. Requires a feed.
    pub id: Option<String>,
    /// Substring of stop ID or name after Unicode lowercasing.
    pub text: Option<String>,
    /// Exact local route ID. Requires a feed and a permitted stop event.
    pub route: Option<String>,
    /// Require service on this GTFS date, YYYYMMDD.
    pub date: Option<u32>,
    /// Inclusive west, south, east, north in degrees. West > east wraps.
    pub bbox: Option<[f64; 4]>,
    /// Order by distance from this point and exclude more distant stops.
    pub near: Option<Near>,
    /// Maximum page size, 1..=4096. Defaults to 100.
    pub max_results: Option<usize>,
    /// Exclusive cursor from the previous page.
    pub after: Option<CatalogueCursor>,
}

/// One GTFS location. Presence does not imply a walkable connection.
#[derive(Debug, Serialize)]
pub struct CatalogueStop<'a> {
    pub feed: &'a str,
    pub id: &'a str,
    pub name: Option<&'a str>,
    /// None for a location without its own coordinates.
    pub point: Option<Coordinate>,
    /// Present only for a radius query. No walking or station costs.
    pub distance_m: Option<f64>,
    pub linked: bool,
    pub mapped_station: bool,
    /// Effective declaration, including inherited values.
    pub wheelchair_boarding: Option<bool>,
}

/// Ordered by distance when requested, then by feed and local ID.
#[derive(Debug, Serialize)]
pub struct Stops<'a> {
    pub stops: Vec<CatalogueStop<'a>>,
    /// None on the last page.
    pub next: Option<CatalogueCursor>,
}

fn position(s: &viafold_kernel::Platform<'_>) -> Option<Coordinate> {
    s.point().map(|[lon, lat]| Coordinate::new(lon, lat))
}

impl Engine {
    /// Browse GTFS locations. A street-only graph has no catalogue.
    pub fn stops(&self, q: &StopsRequest) -> Result<Stops<'_>, String> {
        self.stops_with_cancel(q, &CancelToken::new())
    }

    /// As [stops](Self::stops), with cooperative cancellation.
    pub fn stops_with_cancel(
        &self,
        q: &StopsRequest,
        cancel: &CancelToken,
    ) -> Result<Stops<'_>, String> {
        checkpoint(cancel)?;
        let layer = self
            .network
            .transit()
            .ok_or("stop catalogue requires a transit network")?;
        let mut page = Page::new(q.max_results)?;
        let mut filter = Filter::new(
            q.feed.as_deref(),
            q.id.as_deref(),
            q.route.as_deref(),
            q.text.as_deref(),
            q.after.as_ref(),
        )?;
        let area = Area::new(q.bbox, q.near)?;
        if let (Some(cursor), Some(_)) = (&q.after, q.near) {
            let s = layer
                .platform(&cursor.feed, &cursor.id)
                .ok_or("unknown stop cursor")?;
            let d = area
                .select(position(&s))
                .ok_or("stop cursor is outside this area")?;
            filter.set_distance(d.unwrap_or(0.0));
        }
        let catalogue = layer.catalogue(q.date, cancel).map_err(|e| e.to_string())?;
        let route = q.feed.as_deref().zip(q.route.as_deref());
        catalogue
            .visit_stops(route, cancel, |s| {
                let Some((feed, id)) = s.id().split_once(':') else {
                    return;
                };
                let point = position(&s);
                let Some(distance_m) = area.select(point) else {
                    return;
                };
                let key = Key(distance_m.unwrap_or(0.0), feed, id);
                if !filter.accepts(key, &[s.name()]) {
                    return;
                }
                page.keep(
                    key,
                    CatalogueStop {
                        feed,
                        id,
                        name: s.name(),
                        point,
                        distance_m,
                        linked: s.linked(),
                        mapped_station: s.mapped_station(),
                        wheelchair_boarding: s.wheelchair_boarding(),
                    },
                    |_, _| {},
                );
            })
            .map_err(|e| e.to_string())?;
        filter.check_cursor()?;
        let (stops, next) = page.finish();
        checkpoint(cancel)?;
        Ok(Stops { stops, next })
    }
}
