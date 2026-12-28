//! Translate a kernel path into a typed journey without another routing pass.

use crate::model::{
    Coordinate, Endpoint, Identifier, Journey, Leg, LineString, ScheduleQuality, StreetLeg,
    StreetQuality, StreetVerification, TransitLeg, TransitQuality, TransitRoute,
};
use viafold_kernel::{Itinerary, TransitMode, validate_date};

/// Keep GTFS service hours above 23 on the original service date.
fn clock(seconds: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The kernel prefixes each stop with its feed. Only the first colon is structural.
fn stop(value: &str) -> Result<Identifier, String> {
    let (feed, id) = value
        .split_once(':')
        .filter(|(feed, id)| !feed.trim().is_empty() && !id.trim().is_empty())
        .ok_or("missing feed or stop identifier")?;
    Ok(Identifier {
        feed: Some(feed.into()),
        id: id.into(),
    })
}

fn line(points: Vec<[f64; 2]>) -> Result<Option<LineString>, String> {
    if points
        .iter()
        .any(|[x, y]| !(-180.0..=180.0).contains(x) || !(-90.0..=90.0).contains(y))
    {
        return Err("invalid journey coordinate".into());
    }
    // A missing shape cannot establish even a straight connection.
    Ok((points.len() >= 2).then(|| LineString {
        coordinates: points
            .into_iter()
            .map(|[x, y]| Coordinate::new(x, y))
            .collect(),
    }))
}

/// Attribute each gap to waiting or to staying aboard exactly once.
/// The date anchors the entire service clock.
pub(crate) fn convert(
    it: Itinerary,
    date: u32,
    view: &crate::calendar::View<'_>,
    policy: &crate::RoutePolicy,
) -> Result<Journey, String> {
    let layer = view.transit();
    let evidence = |s| crate::model::EventEvidence::from_source(s, policy.interpolation);
    validate_date(date).map_err(|e| e.to_string())?;
    if it.legs.is_empty() || it.departure_s < 0 || it.total_duration_s < 0 {
        return Err("missing legs or invalid journey times".into());
    }
    let service_date = format!(
        "{:04}-{:02}-{:02}",
        date / 10000,
        date / 100 % 100,
        date % 100
    );
    let start = i64::from(it.departure_s);
    let duration_seconds = i64::from(it.total_duration_s);
    let end = start + duration_seconds;
    let mut cursor = start;
    let mut legs = Vec::with_capacity(it.legs.len());
    let mut boardings = 0u32;
    let (mut walking, mut riding, mut waiting) = (0, 0, 0);
    let (mut cycling, mut driving) = (None, None);
    for leg in it.legs {
        if leg.duration_s < 0 || leg.wait_s < 0 || leg.distance < 0 {
            return Err("negative leg duration, wait or distance".into());
        }
        let wait = i64::from(leg.wait_s);
        let duration = i64::from(leg.duration_s);
        let departure = cursor + wait;
        cursor = departure + duration;
        if cursor > end {
            return Err("leg exceeds journey end".into());
        }
        if leg.stay_seated {
            if !matches!(legs.last(), Some(Leg::Transit(_)))
                || leg.pattern.is_none()
                || leg.expected_wait
            {
                return Err("invalid through service".into());
            }
            riding += wait;
        } else {
            waiting += wait;
        }
        let departure_time = Some(clock(departure));
        let arrival_time = Some(clock(cursor));
        let distance_meters = Some(i64::from(leg.distance));
        let source = layer.and_then(|l| leg.source(l));
        let station_steps: Vec<_> = layer
            .into_iter()
            .flat_map(|l| leg.station_steps(l))
            .map(crate::StationStep::from)
            .collect();
        let geometry_source = if station_steps.is_empty() {
            "unknown"
        } else if leg.mixed_station_path() {
            "osm_and_station_path"
        } else {
            "gtfs_pathway"
        };
        let geometry = if station_steps.iter().all(|s| s.positioned) {
            line(leg.geometry)?
        } else {
            None
        };
        let mut from = Endpoint::default();
        let mut to = Endpoint::default();
        if let Some(shape) = &geometry {
            from.coordinate = shape.coordinates.first().copied();
            to.coordinate = shape.coordinates.last().copied();
        }
        if leg.pattern.is_none() {
            if leg.expected_wait || wait != 0 {
                return Err("expected a street leg without a wait".into());
            }
            let street = Box::new(StreetLeg {
                from,
                to,
                departure_time,
                arrival_time,
                duration_seconds: Some(duration),
                distance_meters,
                geometry,
                // Shape points can include a straight transfer fallback.
                quality: StreetQuality {
                    street_geometry: StreetVerification::Unverified,
                    geometry_source: geometry_source.into(),
                },
                station_steps,
                endpoint_connector: None,
            });
            legs.push(match leg.mode.as_str() {
                "WALK" => {
                    walking += duration;
                    Leg::Walk(street)
                }
                "BICYCLE" => {
                    *cycling.get_or_insert(0) += duration;
                    Leg::Bike(street)
                }
                "CAR" => {
                    *driving.get_or_insert(0) += duration;
                    Leg::Drive(street)
                }
                _ => return Err("unknown street leg".into()),
            });
            continue;
        }
        if TransitMode::from_name(&leg.mode).is_none() || leg.route.trim().is_empty() {
            return Err("missing transit mode or route identifier".into());
        }
        let board = stop(&leg.board_stop_id)?;
        let alight = stop(&leg.alight_stop_id)?;
        if board.feed != alight.feed {
            return Err("one ride cannot span two feeds".into());
        }
        let feed = board.feed.clone();
        let src = source.ok_or("could not verify the selected ride on this graph")?;
        let (source_date, offset) = view.source(date, leg.pattern.ok_or("missing pattern")?);
        from.name = src.board_name.map(str::to_owned);
        to.name = src.alight_name.map(str::to_owned);
        from.stop = Some(board);
        to.stop = Some(alight);
        riding += duration;
        boardings += u32::from(!leg.stay_seated);
        let trip = (!leg.trip_id.is_empty()).then(|| Identifier {
            feed: feed.clone(),
            id: leg.trip_id,
        });
        let schedule = if leg.expected_wait
            || trip.is_none()
            || !src.board.published()
            || !src.alight.published()
        {
            ScheduleQuality::SourceTimeLimitations
        } else {
            ScheduleQuality::Timetable
        };
        legs.push(Leg::Transit(Box::new(TransitLeg {
            stay_seated: leg.stay_seated,
            onboard_dwell_seconds: leg.stay_seated.then_some(wait),
            from,
            to,
            departure_time,
            arrival_time,
            duration_seconds: Some(duration),
            distance_meters,
            geometry,
            trip,
            route: TransitRoute {
                id: Some(Identifier {
                    feed: feed.clone(),
                    id: leg.route,
                }),
                route_type: Some(i64::from(src.route_type)),
                name: src.short_name.or(src.long_name).map(str::to_owned),
                short_name: src.short_name.map(str::to_owned),
                long_name: src.long_name.map(str::to_owned),
                color: None,
            },
            service_date: Some(format!(
                "{:04}-{:02}-{:02}",
                source_date / 10000,
                source_date / 100 % 100,
                source_date % 100
            )),
            service_offset_s: (offset != 0).then_some(offset),
            direction_id: leg.direction_id.map(|x| x.to_string()),
            quality: TransitQuality {
                wheelchair_accessible: src.wheelchair_accessible,
                wheelchair_boarding: src.wheelchair_boarding,
                wheelchair_alighting: src.wheelchair_alighting,
                geometry: if src.shape {
                    "gtfs_shape"
                } else {
                    "stop_sequence"
                }
                .into(),
                schedule,
                board: Some(evidence(src.board)),
                alight: Some(evidence(src.alight)),
                expected_wait: leg.expected_wait,
                frequency_wait: leg.expected_wait.then_some(policy.frequency_wait),
            },
            service: Some(Identifier {
                feed,
                id: src.service_id.into(),
            }),
            headsign: src.headsign.map(str::to_owned),
            trip_short_name: None,
            endpoint_connector: None,
        })));
    }
    if cursor != end {
        return Err("legs and waits do not cover the journey duration".into());
    }
    Ok(Journey {
        clock_date: service_date,
        departure_time: clock(start),
        arrival_time: clock(end),
        duration_seconds,
        walking_seconds: Some(walking),
        waiting_seconds: Some(waiting),
        riding_seconds: Some(riding),
        driving_seconds: driving,
        cycling_seconds: cycling,
        boardings,
        transfers: Some(boardings.saturating_sub(1)),
        legs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_overnight_seconds_and_scoped_ids() {
        assert_eq!(clock(86_401), "24:00:01");
        let s = stop("local:stop:platform").unwrap();
        assert_eq!(s.feed.as_deref(), Some("local"));
        assert_eq!(s.id, "stop:platform");
        assert!(stop("local:").is_err());
    }

    #[test]
    fn does_not_invent_or_reorder_geometry() {
        assert_eq!(line(vec![[1., 2.]]).unwrap(), None);
        assert!(line(vec![[1., 2.], [3., f64::NAN]]).is_err());
        let shape = line(vec![[120., 5.], [121., 6.]]).unwrap().unwrap();
        assert_eq!(shape.coordinates[0], Coordinate::new(120., 5.));
    }
}
