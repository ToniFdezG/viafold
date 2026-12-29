# Advanced Rust analysis

The public `viafold::kernel` module operates directly on `engine.network()`.
It is intended for embedded research and planning applications. Check the
[executable scenarios](../tests/native.rs) for full parameter settings.
Run `cargo test --locked --test native` and
`cargo doc --locked --workspace --no-deps` for the local reference.

**Coordinate order changes at the kernel boundary.** High-level requests
use `Coordinate::new(longitude, latitude)`. The low-level origin and
destination tuples below use `(latitude, longitude)`. All clocks refer
to a service date. The kernel exposes experimental operations that are
not part of the JSON protocol.

## Inspect a network

`transit_stops`, `transit_routes`, `transit_patterns` and
`transit_service_dates` enumerate the linked stops, route shapes, ordered
calls and active dates. Set the second argument of `transit_patterns` to
`false` to avoid collecting every stop time. A stop index and a position
in a pattern are distinct. A trip can visit a stop more than once.
Inspect `gtfs_errors` on each trusted ZIP before building a larger region.

## Trace sparse journeys

Use [`journey_traces`](../crates/kernel/src/itinerary/options/clocks/traces.rs)
when only certain pairs of points and times have demand. Pass one
`JourneyWindow` per pair. Windows can mix departures and deadlines.
`journey_times` instead evaluates every window for each pair.

A `JourneyTrace` contains the outcome and the rides of the selected
journey in travel order. Check `outcome` first. A direct walk, a miss
and a trip rejected for requiring estimates all have no rides.
For each ride, look up `layer.vehicle_at(ride.pattern, ride.trip)`
on the same graph snapshot. Read `vehicle.call(ride.board_pos, equal_stops)`
using the search's interpolation policy. Positions start at zero.
A source `stop_sequence` can start at any nonnegative integer and have gaps.
For an expected wait the vehicle identifies a template only. Its predicted
boarding time cannot identify an observed run.

The [tests](../tests/journey_traces.rs) include two trips served by
one vehicle. The deadline at 08:30:01 selects trips `A:2` and `B:1`
even after a probe one second later fails. Only the first ride adds a
boarding. The second begins with 180 seconds of on-board dwell.
Run `cargo test --locked --test journey_traces` to check these cases,
a repeated stop and mixed windows against the full matrix of pairs and times.

For several clocks on **one** pair, pass the ordered windows to
`journey_series`. This returns one trace for each clock in input order,
including duplicates. Keep the same service-day view to compare any
reconstructed trip with `trace.matches_itinerary(&itinerary)`. This
checks the vehicle sequence and clocks. Verify street geometry and
evidence separately. Use [`Engine::journey_window`](protocol.md#sample-a-journey-window)
for ranked representatives with full legs and a status for every
sample. See the [replay tests](../tests/journey_window.rs).

## Reuse a transit query across departure times

When positions, speed and calendar stay fixed, prepare a `TransitBatch`.
The CLI and Python APIs do this for [sampled matrices](protocol.md#matrix)
and [accessibility](protocol.md#accessibility). In Rust the batch also
lets you control which origins to return. This example uses the
[demo graph](../README.md#try-it).

```rust
use viafold::kernel::{TransitBatch, TransitParams};

let origins = [(38.900, -77.050)];
let destinations = [(38.905, -77.040), (38.910, -77.030)];
let mut p = TransitParams::default();
p.date = 20260715;
p.departure_time = 28500;
p.time_window = 1;
p.max_trip_duration = 60;
p.max_walk_time = 5;
p.max_rides = 2;
p.seed = Some(1729);

let mut batch = TransitBatch::new(engine.network(), &origins, &destinations, &p)?
    .reuse_access();
let early = batch.matrix(28500, 0..1)?;
let late = batch.matrix(28800, 0..1)?;
assert_eq!(early.row(0), [Some(15), Some(35)]);
assert_eq!(late.row(0), [None, None]);
```

An origin range is half-open. Output indices start at zero even if
the requested range starts later. For scores, pass each column in
destination order to `batch.accessibility`. Times are reduced to
seconds before applying the decay function. Calls can arrive in any
order. Dropping the batch releases its street times and timetable view.
[Tests](../tests/reference.rs) compare overlapping chunks and repeated
windows with independent queries.

## Test a service change

```rust
use viafold::kernel::{apply_transit_scenario, transit_scenario_summary, TransitModification};

let change = TransitModification::remove_trips(["R2"]);
let changed = apply_transit_scenario(engine.network(), &[change])?;
let report = transit_scenario_summary(&changed);
assert_eq!(report.trips_after, [0]);
```

The example targets the [transfer fixture](../tests/fixtures). Only the
first vehicle remains. Under a five-minute walking limit, the final
destination becomes unreachable. The original matrix is unchanged.
Adding a stop can require copying streets and rebuilding links and
transfers. Budget for both networks while comparing scenarios.

Scenario selectors currently use raw route IDs. A repeated route ID
can match multiple feeds. Check the selection and summary before using
a result. Stop IDs from an imported network include the feed prefix.
A new route can use explicit seconds per stretch or an estimated road
speed. Changed call times are scenario estimates. Save the derived graph
to a new name to retain the modification history.

## Compare time and fare

Create a `FareStructure` with `setup_fare_structure`. Specify your
own units, route fares, discounts and validity window. Validate the
structure with `validate_for` before passing it to `TransitParams`.
Use `write_fare_structure` and `read_fare_structure` to keep the policy
separate from the graph. Use `pareto_frontier` to retain travel-time
improvements across distinct fare cutoffs.

Fare searches apply the same boarding and alighting prohibitions as
unpriced searches. A traveler may remain on board through a closed
call. The lookup key is the pair of agency and route IDs. Both may
contain punctuation. Supply one row per key and a short or long name.
Identical keys in two feeds share one policy. If the operators charge
different fares, namespace the input IDs before building the graph.

For [through services](protocol.md#staying-on-board) the fare model
charges the route at boarding. A linked route can appear in the expanded
route list without increasing `n_rides`. The time spent on board between
the two trips contributes to ride time. A surcharge for crossing a zone
or changing lines on the same vehicle needs a different fare policy.

The starting model is a configurable assumption. It does not derive
a verified local tariff from the service calendar. Fare-aware search
samples departure instants within the minute and uses cent-rounded
cutoffs. Even a one-minute window can differ from a fixed-second query.
The fixture checks the 2.49 and 2.50 boundaries, enables and removes a
transfer discount, and tests serialization.

A fare matrix builds one [timetable](../ARCHITECTURE.md#arrival-and-departure-storage) for all
origins. Use `TransitBatch` with the same graph, date, endpoints and
fare policy to change the departure window or process a range of
origins. Start a new batch for a different fare cap, or use
`pareto_frontier` for several caps in one query. A fixed seed keeps
the same draws across worker counts and repeated windows. The
percentiles are sorted with duplicates preserved. A missing result
stays missing even if a different fare cap reaches the destination.

## Inspect individual samples

Use `expanded_travel_time_matrix` to examine access, wait, ride, transfer
and egress durations in tenths of a minute, plus route IDs and draw
order. Destinations without any record may be absent. Use
`arrival_departure` to compute the start date and time for
`arrival_travel_time_matrix` and set `time_window = max_trip_duration`.
This operation searches a minute grid relative to the deadline.

The fixture's latest sampled time is 28,681 seconds for a deadline of
30,601. The [detailed search](protocol.md) can start at 28,738 on its
one-second clock. An analysis result should never substitute for the
final feasibility check. Fare, expanded and arrival matrices use the
analysis transfer model described in [the protocol](protocol.md#calendars-and-transfer-rules).

Expanded records and fare frontiers are materialized. Keep origin batches
small, set `n_threads` and pass a `CancelToken` when cancellation matters.
The high-level matrix and accessibility interfaces stream bounded rows.

## Evaluate a facility plan

Read the [clinic example](facilities.md) for maximum coverage, set
covering, p-median, p-center, capacity, group budgets and floating
catchments. `distance_pairs` accepts longitude first. The siting
algorithms also accept fractional costs computed outside the engine.

## File exports

Use `kernel::CsvOutput` to route chunks of origins and write matrix,
expanded and accessibility results. Use `write_itineraries_csv` or
`write_trip_options_csv` for one CSV per pair with optional WKT geometry.
See [tested examples](../tests/exports.rs) for quoting, column order,
departure clocks and partial chunks.

Use trusted data and a fresh, writable directory per run. A writer can
replace files and skips empty results. An I/O error can leave earlier
files in place. Shape mismatches, bad filename components and duplicate
output names are rejected before writing. Names must be unique ignoring
ASCII case and under the filesystem's own Unicode normalization. Identifiers
are data, never formulas. Import these columns as text in spreadsheets.
