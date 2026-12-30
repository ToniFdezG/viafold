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

## Model shared service

Use [frequency assignment](frequency-assignment.md#inspect-the-kernel)
for pooled ride intervals and expected times under a first-arrival strategy.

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
lets you control which origins to return. Preparation checks that every
active trip selected by mode and route has an arrival and a departure
per stop. The same check applies to frequency templates with and
without fares, even when the destination list is empty.

For sampled fare matrices, a vehicle can be boarded exactly at the
minimum boarding time. The last departure of a sampled period can
fall on its end second, shifted to the boarding stop. This rule
differs from [published frequency schedules](protocol.md#calendars-and-transfer-rules)
in a detailed journey.

This example uses the [demo graph](../README.md#try-it).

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

## Choose the Rust itinerary search

Use [`Engine::route`](protocol.md#detailed-route) for one passenger
clock and [`journey_window`](protocol.md#sample-a-journey-window)
for explicit samples. Neither requires a migration. For a list of
paired origins and destinations, replace `kernel::detailed_itineraries`
and `kernel::detailed_itineraries_noted` with `kernel::trip_options`.
Run the [complete Rust example](../examples/paired_itineraries.rs)
on the [demo graph](installation.md#your-first-network).

```sh
cargo run --locked --example paired_itineraries -- "$D/demo.viafold"
```

Start from `TripOptionsParams::default()` in place of `ItineraryParams`.
Copy the modes, route selection, service date, departure second,
window in minutes, leg and trip limits, speeds, cycling stress limit,
scenario, fares, worker count, cancellation token and `osm_link_ids`.
Keep `itineraries = true`. A finite `max_fare` requires a fare
structure. The comparison rounds to cents. With a 2.50 price per
boarding and no discounts, two boardings cost exactly 5.00.

Select `criteria = vec![Criterion::Time]`. For priced alternatives
include `Criterion::Fare` as well. Replace `shortest_path = true`
with `max_options = 1` and the default stop grouping. For alternatives
leave `max_options = 0` and choose the grouping below.

| Former transit request | Sampling and direct street policy | Grouping for alternatives |
| --- | --- | --- |
| Frequency service, a positive transfer minimum or a prohibition anywhere in the layer, before filtering | Defaults, one clock per minute starting at the requested second, street and transit compete | `Routes` |
| Other schedules, fastest unpriced result | Defaults. Set `timing.prefer_less_walking = true` to favor less walking on ties | Fastest only |
| Other schedules, priced | `DepartureSampling::Origin { seed: None }` and `separate_street = true` | `Routes` |
| Other schedules, unpriced alternatives | Same origin sampling and separate street trip | `RoutesWithin { seconds, max_labels }` |

For the last row convert nonnegative `suboptimal_minutes` to seconds
with checked multiplication by 60. Choose a [label budget](#retain-nearby-scheduled-departures)
even for a zero margin. Require a zero margin for the other rows.
Street-only requests use the defaults for sampling and grouping.
An equal-duration representative or the order of tied alternatives
[can change](accuracy.md#migrate-paired-itinerary-callers).

Supply equal-length arrays of `(latitude, longitude)`. The outer
list follows input order, including repeated pairs. An empty inner list
means no feasible trip. Map each `TripOption` to its `itinerary` for
`kernel::write_itineraries_csv`. Treat a missing requested itinerary
as an error. Propagate `RouteError::Invalid` and `RouteError::Cancelled`
for the batch.

For calls requesting transit, replace `ItineraryNotes::expected_waits`
and `transfer_constraints` with `TransitLayer::has_frequencies()` and
`has_transfer_constraints()`. Inspect `ItineraryLeg::expected_wait`
on each ride. A graph may contain both published and estimated rides.
The passenger search uses the declared turn restriction order in both
directions. It has no history-dependent warnings or scheduled search
retry list. Remove `history_dependent`, `warnings()`, `expected_wait_note()`,
`mcraptor_fallbacks` and the `fail_fast_raptor` test switch.

In the [regression fixture](../tests/service/itineraries.rs), the
first vehicle arrives at 08:10. A departure at 08:15 allows 300
seconds. A minimum of 301 seconds forces the passenger to wait until
08:25 and arrive at the door at 08:40:01. A prohibition still allows
a passenger to finish their journey on the transfer platform.
The [sampled matrices](protocol.md#calendars-and-transfer-rules)
can reach the destination via the earlier change in both cases.
Run `cargo test --locked --test service itineraries::` to check
the two contracts.

## Group trips by route

`kernel::trip_options` returns one list per input pair, in input order.
The default `OptionGrouping::Stops` separates changes in boarding
or alighting stops, fare, number of transfers or time on foot.
`OptionGrouping::Routes` groups transit choices by their ordered,
feed-scoped route IDs. Two feeds can use the same local ID without
merging. Different vehicles, stops and walking times can share a group.

For a route group, each departure appears once with its shortest
duration. The representative minimizes duration, fare, transfers,
walking and departure in that order. A feasible direct street trip
appears once at the window start, followed by transit choices ordered
by leg count and representative rank. Apply `max_options` after this
ordering. Use the default grouping and `max_options = 1` for the fastest
choice. Select `Criterion::Time` for a time-only search.

By default the street trip competes with transit at every clock. Set
`separate_street = true` to compute transit choices independently
even when the direct trip beats them. This also fixes the street
departure at the window start when using sampled transit departures.
Both controls apply to departure windows. Arrival deadlines, explicit
journey clocks and frequency assignment reject them.

A selected trip must have one arrival and one departure per stop.
An inconsistent timetable returns an input error even for an empty
batch. A valid pair with no feasible itinerary has an empty list.

Check the graph's `TransitLayer::has_transfer_constraints()` to learn
whether a positive minimum or prohibition exists, independently of
`has_frequencies()`. Only `ItineraryLeg::expected_wait` on an actual
ride indicates use of an estimated wait. See the [paired tests](../tests/service/itineraries.rs).

### Retain nearby scheduled departures

Use `OptionGrouping::RoutesWithin { seconds: 60, max_labels: 100_000 }`
to retain routes within a one-minute margin. The label budget is an
example. Size it for the network, batch and available memory. Select
only `Criterion::Time`. This mode requires scheduled transit without
frequency periods, positive transfer minima, prohibitions or a fare
model. It accepts both minute steps and origin-seeded departures.

The margin is **inclusive** and evaluated per departure. At a shared
stop, a passenger arriving no later with fewer boardings can displace
a slower one even inside the margin. Two different feeder routes that
survive at the stop remain distinct on a common onward vehicle. At the
door the margin compares elapsed seconds after each final walk. Set
`separate_street = true` to apply the margin to transit independently.
A route outside the margin at an intermediate stop can disappear even
if it could catch the same later connection. The preference for less
walking can break a tie within a route. It cannot extend the margin.

The worker compares route sequences through existing predecessor
links. `max_labels` counts admitted states, including discarded states
held for reconstruction, per scan of one departure. Zero or exhaustion
returns an error for the batch. The output limit `max_options` applies
after ranking. It cannot replace this work budget. See the [clock and
limit tests](../tests/service/alternatives.rs).

## Choose departure samples

`kernel::trip_options` starts at `departure_time` and advances in
60-second steps by default. To reproduce the clock draws of a fare
matrix with one draw per minute, set `TripOptionsParams::sampling`
to `DepartureSampling::Origin { seed: Some(1729) }` and use the same
seed, origin, window length and starting second. Use `seed: None` to
derive the departure sequence from the origin alone.

The sampler draws as many clocks as there are minutes in the window.
The seconds are ordered and two can fall in the same minute. For
example, the [four-minute fixture](../tests/service/sampling.rs)
starting at 28,500 with seed 1729 draws 28,516, 28,558, 28,622 and
28,704 at its middle stop. `TripOption::departures` contains only the
clocks at which that option was selected. `totals_s` is aligned with
these clocks. The representative has the shortest duration and uses
the earlier departure on a tie.

This setting selects departures only. Passenger options still apply
transfer restrictions and use expected waits for unscheduled service.
Matrix headway offsets follow the [sampling rules](protocol.md#calendars-and-transfer-rules).
The origin sampler rejects a window of exactly 200 minutes. Use the
minute grid for arrival deadlines, explicit journey clocks and
frequency assignment.

## Compare time and fare

Create a `FareStructure` with `setup_fare_structure`. Specify your
own units, route fares, discounts and validity window. Validate the
structure with `validate_for` before passing it to `TransitParams`.
Use `write_fare_structure` and `read_fare_structure` to keep the policy
separate from the graph. Use `pareto_frontier` to retain travel-time
improvements across distinct fare cutoffs.

Fare searches apply the same boarding and alighting prohibitions as
unpriced searches. A traveler may remain on board through a closed
call. Give each route a short or long name. The lookup key uses
the agency and route IDs, with a [feed ID](#set-fares-across-feeds)
when that pair has different prices in different feeds.

For [through services](protocol.md#staying-on-board) the fare model
charges the route at boarding. A linked route can appear in the expanded
route list without increasing `n_rides`. The time spent on board between
the two trips contributes to ride time. A surcharge for crossing a zone
or changing lines on the same vehicle needs a different fare policy.

The starting model is a configurable assumption. It does not derive
a verified local tariff from the service calendar. A fare matrix
samples departure instants within the minute and uses cent-rounded
cutoffs. Even a one-minute window can differ from a fixed-second query.
The fixture checks the 2.49 and 2.50 boundaries, enables and removes a
transfer discount, and tests serialization.

With a fare policy, `max_rides` counts boardings. Even the
largest accepted value (`i32::MAX`) allows a second boarding
if the timetable, transfer and fare rules permit it. The
[fare router](../crates/kernel/src/transit/mcraptor.rs) can skip
transfers after the last ride. The final walk to the destination
still counts toward the travel time limit.

A fare matrix builds one [timetable](../ARCHITECTURE.md#arrival-and-departure-storage) for all
origins. Use `TransitBatch` with the same graph, date, endpoints and
fare policy to change the departure window or process a range of
origins. Start a new batch for a different fare cap, or use
`pareto_frontier` for several caps in one query. A fixed seed keeps
the same draws across worker counts and repeated windows. The
percentiles are sorted with duplicates preserved. A missing result
stays missing even if a different fare cap reaches the destination.

For scheduled fare searches each [batch](../crates/kernel/src/transit/matrix/batch.rs)
shares an index of departure bounds between its workers. The
first eligible active trip in pattern order wins, including
when vehicles overtake. The departure must be strictly later
than arrival plus 60 seconds of boarding slack. Updates to a
graph require a fresh batch. The previous batch keeps its
original sources and clock bounds.

Policy costs are expressed in currency units. For amounts
strictly between `0.00001` and `2147483647`, [fare preparation](../crates/kernel/src/fares/numbers.rs)
rounds the fractional part to four decimal places with ties
to even. It then narrows the decimal value to a 32-bit float,
multiplies by 100 at that precision and rounds to cents with
ties toward positive infinity. For example, 1.004949 yields
100 cents and 1.004951 yields 101. Zero stays zero. Other
magnitudes use the general-format conversion before narrowing.

A row of `fares_per_transfer` gives the combined price for
an ordered pair of types. A price of zero is a rule. An
absent rule charges the next full fare unless an unlimited
transfer applies. If a pair occurs more than once, the last
row wins. A policy with only a few rules can contain many
types without allocating a square of empty cells. The
[discount table](../crates/kernel/src/fares/discounts.rs)
uses a flat array when four bytes per possible pair fit
within eight bytes per supplied rule. Otherwise it stores
one row offset per type, a final offset and eight bytes per
distinct rule. These counts describe the prepared table.
They exclude input strings and temporary storage.

### Start with no transfer discounts

For a sparse tariff, pass `InitialTransfers::None` to
`setup_fare_structure_with_transfers`. The [Rust example](../tests/native/fare_feeds.rs)
builds a two-feed policy with a 2.50 base price and no discounts.
Two rides cost 5.00. Adding one rule for the ordered pair
`GENERIC` to `GENERIC` changes the cost of the same journey to
3.25. For two distinct types, add the reverse direction
separately. Check the example at 3.24 and 3.25 with

```sh
cargo test --locked --test native add_only_the_transfer_prices_needed_by_a_network
```

With `n` types, the original `setup_fare_structure` helper creates
`n × n` joint prices. The initial transfer rows have a 64 MiB
budget. To set your own limit, use `InitialTransfers::AllPairs { max_bytes }`.
Count the row structures and both UTF-8 names in each row. This
excludes allocator overhead, temporary indices and the rest of the
policy. The builder checks the size before generating pairs and
returns an error if it would exceed the budget. It never returns
a partial list. A loaded or manually edited policy is independent
of this builder limit.

Names such as `A&B` stay intact. The [builder](../crates/kernel/src/fares/builder.rs)
uses the original bucket order, then insertion order within each
bucket. A crowded bucket that previously failed to build follows
the same tie rule. The display order affects neither identity nor
the selected price.

### Set fares across feeds

Start with `setup_fare_structure(&net, 2.50, "GENERIC")`. When the same
agency and route IDs occur in several feeds, the builder sets
`FarePerRoute::feed_id` on those rows. Unique pairs keep a shared
row. Use distinct, nonempty feed IDs without colons. Local agency
and route IDs may contain colons.

For a pair of local IDs, choose one of two policies.

| Rows for the pair | Fare lookup | Transfer between the two feeds |
| --- | --- | --- |
| One row with `feed_id = None` | Apply that price in both feeds | Same route |
| One row per feed with `feed_id = Some(id)` | Use each feed's own row | Different routes |

To charge 2.50 on the first feed and 4.00 on the second, enable
`use_route_fare` for the generic type and set each row's `route_fare`.
With `max_discounted_transfers = 0.0`, two boardings cost 5.00
or 8.00 within each feed. Crossing between them costs 6.50.
By default the starting policy allows one discounted transfer.
Keep that discount only if it represents the agreement between
operators. To set separate discount rules, assign separate fare
types and edit `fares_per_transfer` too.

Call `validate_for` after edits. It rejects duplicate prices,
a mixture of shared and scoped rows for one pair, unknown feeds
and uncovered patterns. Rows can appear in any order. Legacy
archives keep their shared prices. A scoped policy adds a
`feed_id` column to `fares_per_route.csv` in the policy archive.
An unquoted empty field or unquoted `NA` means shared. The
writer quotes a literal `"NA"` ID. Use a reader that understands
this column to preserve feed identity. The graph needs no rebuild.

Run the [matrix and itinerary example](../tests/native/fare_feeds.rs)
on the bundled two-feed fixture.

```sh
cargo test --locked --test native fare_feeds
```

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
