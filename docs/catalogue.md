# Find a stop and its lines

A rider knows the name of a transfer stop. Which lines serve it today?
Start with `stops`, then query `routes` using the returned `feed` and
`id`. Use [the stop board](protocol.md#check-departures-and-arrivals)
to see specific departures or arrivals. All three read the same graph.

## Try it

Run [the Rust example](../examples/catalogue.rs). It builds the
[synthetic transfer](first-journey.md), reads one line per page and
checks the matching timetable.

```sh
cargo run --locked --example catalogue
```

```text
fixture X R1 T1
fixture X R2 T2
```

R1 ends at X. R2 starts there. Both serve X, but only R2 appears on a
departure board for X. A stop with restricted pickup can still be a
valid destination. Check both directions before interpreting a gap.

For a loaded graph use [Python](python.md#which-lines-serve-this-stop)
or send the [same requests](protocol.md#find-stops-and-lines) to the
CLI or [HTTP service](http.md#send-one-query). The `routes` operation
lists transit lines. Use the singular [`route`](protocol.md#detailed-route)
for a door-to-door journey.

## Choose a filter

All supplied filters apply together. Read `info.feeds` for the graph's
exact namespaces. Identifiers are case-sensitive. Preserve literal
colons in local IDs and keep them separate from the feed. A route's
short name, agency and local ID serve different purposes.

| Field | Applies to | Selection |
| --- | --- | --- |
| `feed` | Both | One exact graph namespace |
| `id` | Both | One exact stop or route ID within a required `feed` |
| `text` | Both | Substring of the local ID or name. Search both short and long line names. Trim the query and lowercase both sides using Unicode. Accents remain significant |
| `date` | Both | One GTFS service date, including calendar exceptions and any installed trip updates for that date |
| `route` | Stops | Locations served by this exact line in the required `feed` |
| `stop` | Routes | Patterns serving this exact stop in the required `feed` |
| `mode` | Routes | One uppercase [transit mode](../crates/kernel/src/transit/raptor.rs) |
| `bbox` | Stops | Inclusive `[west, south, east, north]` in degrees. West greater than east crosses the antimeridian |
| `near` | Stops | `{"point":[longitude,latitude],"radius_m":number}`. An inclusive nonnegative radius, including zero |
| `max_results` | Both | One to 4,096 rows per page, default 100 |
| `after` | Both | The `next` object from the preceding response |

A valid lookup with no match returns an empty page. Invalid input
returns an error. Examples include a blank name filter, a stop ID
without a feed, an unknown mode, a nonexistent date, an invalid area,
a stale cursor outside the selection and a street-only graph.

## Read the results

**Stops.** With no date or line restriction, the inventory includes
unlinked locations, parent stations, entrances and indoor nodes.
A `date` or `route` requires a retained trip on a matching pattern.
The stop must permit pickup before the last position or drop-off
after the first. Conditional calls count. Repeated visits can qualify
at different positions. This checks an individual call under the graph's
access profile. It does not prove a usable journey to another stop.

The `point` is the location's own WGS84 longitude and latitude.
An indoor node with no coordinates has `point: null` and cannot match
a spatial filter. A parent used internally for indexing cannot supply
the missing position. `linked` marks a street vertex. `mapped_station`
marks a station with mapped paths. `wheelchair_boarding` includes
inherited declarations and stays null when unknown.

A radius request reports `distance_m` along a sphere of mean radius
6,371,008.8 metres. Otherwise the field is null. A river, gate or
one-way street can make the nearest stop impractical. To check a walk
in either direction use [`stop_access`](protocol.md#walk-to-or-from-stops).

**Lines.** Each row groups retained patterns for one `(feed, route_id)`.
Read `short_name`, `long_name`, `agency_id` and `agency_name` for
display. `route_type` retains the GTFS code. `mode` is null for an
unclassified type. `patterns`, `scheduled_trips` and
`frequency_templates` count only the matching patterns and trips.
Several calls at one stop count a pattern once. A frequency template
counts once even with many exact or inexact periods. Use
[`supply`](service.md) to estimate departures.

When available, `example_trip` is a matching ID in graph order.
A dated search lets you look up its [timetable](protocol.md#inspect-a-graph-or-a-trip)
on the same snapshot. Without a date, counts include all retained
versions, even inactive ones. A dated update can split a trip into
multiple versions. Read the dated result for that day's service.
This catalogue addresses feed-scoped GTFS records. In a Rust scenario,
give added stops scoped IDs when you need to discover them.

## Read every page

Without proximity, rows sort by feed then local ID in ascending string
order. Proximity adds distance as the primary key. Return the last
key in `next` as `after`. Stop when `next` is null. Viafold recomputes
the distance of the reference stop, preserving exact ties without a
rounded distance in the cursor.

Keep the query filters and graph revision fixed across requests. A
cursor must still match, but it does not lock a snapshot or encode the
filters. After a reload, restart the scan. Use a single pinned Rust
engine or a process without refresh for a consistent full export.

A page scan borrows strings from the graph and keeps at most
`max_results` distinct rows. Dated scans mark active service IDs.
A stop scan restricted by line or date also marks selected stops.
Each mark uses one bit, rounded to whole 64-bit words. Each new page
rescans the selection. For a full native scan the kernel
[visitors](../crates/kernel/src/itinerary/source/catalogue.rs)
can consume stops and patterns directly, without sorting or paging.

## Reconcile a feed

If a line is missing, check `info.dropped_trips` before adjusting
routing limits. Each feed has seven import counters covering all dates.
A rejected trip contributes to its first failing check.

| Counter | Check the source |
| --- | --- |
| `no_stop_times` | No calls for a trip |
| `unknown_stop`, `unknown_route`, `unknown_service` | Missing references in the corresponding tables |
| `missing_end_time` | No usable time at the first or last call |
| `negative_time` | A negative dwell or a hop arriving before the preceding departure |
| `invalid_frequencies` | A frequency template with no retained periods |

Counters describe the original build. They exclude later cancellations,
service changes and unsupported on-demand trips. An import can also
fail validation before producing a graph. Keep the
[feed validation report](installation.md#check-one-feed-before-building)
and original inputs. On a service crossing midnight, check the
[GTFS clock](protocol.md#overnight-trips) before assuming a negative
duration.

See [the inventory comparison](reference-checks.md#stop-and-line-inventories)
and [regression cases](../tests/catalogue.rs).
