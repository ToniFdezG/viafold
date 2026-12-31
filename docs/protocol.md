# Viafold stream protocol

The [local HTTP service](http.md) and command-line stream share this
schema. The stream uses UTF-8 NDJSON over standard input and output. Send one
JSON object per line, at most 1 MiB including the newline. Keep the process
alive between requests. Read through the terminal response before writing
the next request. Responses are ordered. There is no request multiplexing.
Diagnostic output goes to standard error. Review the [compatibility
policy](upgrading.md#choose-a-version) before changing versions.

For direct Parquet and CSV output see [file exports](export.md). Only
a stream started with an explicit output directory accepts the additional
local export operation.

For [GTFS Realtime](realtime.md), start the process with one or more
`--updates FEED YYYYMMDD FILE.pb` options. Read the current `snapshots`
in `info` and use `{"op":"alerts"}` for the alert list. An operator can
send `{"op":"refresh"}` over standard input to reload the entire set.
Neither control accepts a path in the request. HTTP rejects `refresh`.

## Validate a routing request or response

The [routing schema](../schemas/routing.schema.json) is a self-contained
JSON Schema 2020-12 document. Store a copy from the revision you support.
All references point inside the file. The document validates **one
record**. Use `#/$defs/Request` for input or `#/$defs/Response` for
one output record. Check `#/$defs/Error` for a failed operation. Use
the whole document as the reference base when selecting a definition.

| Operation | Request definition | Successful output | Order |
| --- | --- | --- | --- |
| [`matrix`](#matrix) | `MatrixRequest` | `MatrixRow`, then `End` | Clock, origin, ascending percentile |
| [`journey_matrix`](#journey-matrix) | `JourneyMatrixRequest` | `JourneyRow`, then `End` | Origin, clock |
| [`journey_durations`](#duration-only) | `JourneyMatrixRequest` | `DurationRow`, then `End` | Origin, clock |
| [`route`](#detailed-route) | `RouteRequest` | `Route` | One candidate or null |
| [`plan`](#compare-alternatives) | `PlanRequest` | `Plan` | One record with the alternatives |
| [`journey_window`](#sample-a-journey-window) | `JourneyWindowRequest` | `JourneyWindow` | Ordered samples and ranked choices |
| [`via`](#visit-a-sequence) | `ViaRequest` | `Via` | One sequence or null |

Other operations, graph startup failures and HTTP status responses
are outside this schema. Check the [transport](http.md#handle-failures)
before reading NDJSON. Reject unknown request fields. Readers can
ignore additional response fields. Encode integers without a decimal
point or exponent. A schema validator can treat `1.0` as an integer
while Viafold expects `1`. The engine also checks calendar dates,
timetable availability, mode restrictions and limits involving
several fields, including the total number of cells.

### Check a complete matrix reply

1. Count the requested origins and clocks **including duplicates**.
   Multiply those counts. For `matrix` only, also multiply by the
   number of percentiles, one by default.
2. Check the indices, clock, order and number of columns against the
   request. A [duration row](#duration-only) uses seconds. A [sampled
   row](#matrix) uses minutes. A missing duration and zero have
   different meanings.
3. Accept the result only when `end.rows` equals both the expected
   count and the number of complete rows read. For two requested
   departures and one origin at P50, one row followed by `{"type":"end","rows":1}`
   is incomplete. An [error](#errors) also invalidates preceding rows.

The [contract check](../scripts/check_contract.py) runs the shared
examples with a synthetic timetable, including a delayed trip. See
[the test command](../CONTRIBUTING.md#check-routing-contracts) for
single-version and cross-version checks.

## Inputs

Coordinates are WGS84 `[longitude, latitude]` in degrees. Dates are numbers
in YYYYMMDD form. Query clocks are integer seconds on the GTFS service
clock, from 0 to 86,399 by default. Use [clock](#convert-a-service-clock)
to convert civil times or Unix seconds. Transit requires active service on the selected calendar
or in the requested adjacent-day view. Walking matrices only require a valid calendar date.
Unexpected fields, misspelled modes and invalid ranges fail the request.

| Optional field inside `limits` | Default | Meaning |
| --- | ---: | --- |
| `walk_minutes` | 20 | Integer 1 to `trip_minutes`. Maximum walk per leg. Also the total limit for a walking matrix. |
| `trip_minutes` | 120 | Integer 1 to 240. Total journey horizon, including waits. |
| `rides` | 3 | Integer 1 to 8. Boarding a second vehicle counts as the second ride. |
| `walk_kmh` | 3.6 | Walking speed from 0.1 to 12 km/h. |
| `bike_kmh` | 12 | 0.1 to 80 km/h on rideable edges. |
| `bike_max_lts` | 2 | Highest level of traffic stress to ride, 1 to 4. |
| `max_snap_m` | unset | Reject an endpoint beyond this straight street gap, 0 to 1,600 m. |
| `transit_modes` | all | Nonempty list of unique names. See [supported modes](../crates/kernel/src/transit/raptor.rs). |
| `route_filter` | unset | [Include or exclude lines](#select-transit-routes) by feed and GTFS route ID. |
| `seed` | 1729 | Integer 0 to 2,147,483,647 for frequency draws in transit matrices. |
| `threads` | 1 | Upper bound from 1 to 8. Single-pair queries always use one worker. |
| `extended_hours` | false | Allow seconds through 172,799 on one service date. See [overnight trips](#overnight-trips). |
| `adjacent_days` | false | Combine overlapping service dates for transit and enable the extended query clock. |

### Select transit routes

Use `limits.route_filter` to test how a trip changes when a line is
unavailable. On the [demo network](../examples/transfer.ndjson), R1
still reaches the transfer in 15 minutes. Without R2, the second
destination is unreachable within the five-minute walk limit.

```json
{"op":"matrix","date":20260715,"departures_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.04,38.905],[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"route_filter":{"exclude":[{"feed":"fixture","route":"R2"}]}}}
```

The stream returns a row and a terminal count.

```json
{"type":"row","sample":0,"departure_s":28500,"origin":0,"percentile":50,"network_has_frequencies":false,"minutes":[15,null]}
{"type":"end","rows":1}
```

Supply exactly one of `include` or `exclude`, with 1 to 256 unique
pairs. Use the feed namespace from `info` and the original `route_id`
from the feed or a [stop board](#check-departures-and-arrivals).
A colon in a local ID is literal. An unknown pair is an error. A known
line with no service on the chosen date contributes no vehicles.

The filter applies to every transit segment, including a change of
line [on the same vehicle](#staying-on-board). It combines with
`transit_modes`, service calendars and cancellations. The search
can choose another line or a direct walk. Street-only modes reject the
filter. Journeys, visits, both matrix types, accessibility and reach
use the same restriction. Stop boards and timetable inspection still
describe the full network.

### Convert a service clock

Use `clock` to obtain `at_s` for routing or to display results in
local time. This example uses the [demo network](../README.md#try-it)
in `America/New_York`. The last three inputs describe the same arrival.

```json
{"op":"clock","date":20260715,"times":[{"local":"2026-07-15T07:55:00"},{"at_s":30601},{"instant":"2026-07-15T12:30:01Z"},{"unix_s":1784118601}]}
```

The response contains `date`, `agency_timezone`, `origin_unix_s` and
`times`. Each entry gives all four representations. The example
returns service seconds `28500`, `30601`, `30601`, `30601` in order.

| Key | Input | Output for the arrival |
| --- | --- | --- |
| `at_s` | Elapsed seconds from 0 to 172799 | `30601` |
| `local` | Unique agency time in `YYYY-MM-DDTHH:MM:SS` form | `2026-07-15T08:30:01-04:00` |
| `instant` | A timestamp with `Z` or a signed `HH:MM` offset | `utc` is `2026-07-15T12:30:01Z` |
| `unix_s` | Integer Unix seconds | `1784118601` |

Give exactly one key per input. Feed a returned `local` value back as
`instant` since it includes the offset. Keep the date fixed across a
batch of 1–4,096 entries. A transit graph with a recognized agency zone
is sufficient, even on a day without scheduled trips. Actual journey
queries still use their own [clock limits](#overnight-trips).

An invalid value rejects the batch. Conversion errors identify the
zero-based index. Fractional seconds, leap seconds, historical offsets
that include seconds and dates outside years 1–9999 cannot round-trip
through this interface. A skipped local time is invalid. If the same
time occurs twice, send an `instant` with an explicit offset.
See the [Python example](python.md#convert-a-local-time) for the two
occurrences of 01:30 on a clock change day.

### Overnight trips

A [GTFS time](https://gtfs.org/documentation/schedule/reference/#field-types)
such as Friday 24:30 belongs to Friday's service. For schedules like this,
set `limits.extended_hours` to true. Use Friday's date and 88,200 as
the integer clock. A returned journey keeps Friday as `clockDate` and
represents the arrival as `24:30:00`. Matrix departure windows, activity
stays and route search windows must fit the configured clock. Matrix
travel times may extend beyond the sampled departure window.

The [overnight fixture](../tests/fixtures/night.zip) has a Friday 24:00
first boarding and a 24:30 final alighting. Querying the Friday 24:30:01
deadline gives a latest start of 23:58:58. A deadline one second earlier
is unreachable. Saturday has no service. The [regression test](../tests/service.rs)
also checks a timed stay after midnight.

To change between vehicles on **different service dates**, use
`"limits":{"adjacent_days":true}` on a transit request. This includes
past-midnight vehicles from earlier service dates and early service on
the following dates. It also enables extended query hours. The default
keeps one service date. A deadline cannot search back before the anchor
clock starts. For a deadline just after midnight, anchor on the previous
date and include the elapsed seconds between service origins.

In the [two-day fixture](../tests/fixtures/cross_calendar.zip), leave at
23:50 on Friday 2026-07-17. Ride A:1 from 23:55 to 24:05, then Saturday
B:1 from 00:10 to 00:20. The final walk takes one second. The journey
returns `clockDate` Friday and `arrivalTime` 24:20:01. The second ride
keeps Saturday as its `serviceDate` and 86,400 as `serviceOffsetS`.
Subtract that signed offset from any ride clock to recover the original
GTFS time. An absent offset means zero. Query a timetable with the actual
vehicle date. Realtime changes follow that date too.

All clocks are **elapsed service seconds** from local noon minus 12 hours
in the network time zone. Day origins can be 23 or 25 hours apart.
The adjacent-day view needs
one recognized IANA zone and source vehicle clocks within 48 hours.
[Regression tests](../tests/service.rs) compare it with equivalent
single-date schedules for departures, deadlines, percentiles and contours.

A graph revision keeps one adjacent-day timetable. A different date or
a longer horizon can require a replacement. Queries covered by the
current timetable can proceed during that work. Cancelling a waiting
reader leaves the builder running. Rust callers can also pass a token
to `kernel::calendar_window_with_cancel` when projecting dates directly.
See the [cache rules](../src/calendar.rs) and [concurrent date tests](../tests/service.rs).

### Calendars and transfer rules

Use one `agency_timezone` across agencies and feeds. The builder checks
its syntax and equality, without resolving aliases or daylight-saving
transitions. `info` reports the shared name or null on street-only graphs.
Feed names scope stop, service, route and trip IDs. The first colon
separates the feed from a stop ID in the kernel. A colon inside a raw ID
is preserved. A calendar exception adds or removes service on its date.

Detailed routing uses directed [GTFS transfers](https://gtfs.org/documentation/schedule/reference/#transferstxt)
at the alighting and boarding stops, including rules on parent stations.
A type 2 transfer imposes a minimum interval `M` between alighting
and boarding. Let `W` be the walk in seconds and `S` the passenger's
`transfer_slack_s`. Choose the [detailed policy](#detailed-route)
that matches the passenger's requirements.

| `transfer_slack_mode` | Required gap | Interpretation |
| --- | --- | --- |
| `after_walk` (default) | `max(M, W + S)` | The published minimum can include the passenger's margin. |
| `after_minimum` | `max(M, W) + S` | Reserve the margin after both the walk and the published minimum. |

An exact fit is allowed. With a 17-second walk, a minimum of 102 seconds
and 120 seconds of slack, the first policy needs 137 seconds. The
second needs 222. Both policies count the walk once and agree when
there is no minimum, no margin or the walk takes at least `M` seconds.
A passenger staying aboard does not make a new boarding.

A type 3 rule forbids the change. More specific trip or
route selectors take precedence. Equally specific conflicting matches
use the stricter minimum. Duplicate selectors fail compilation.

Types 0 and 1 still require a physically reachable transfer. There is
no prediction of a held vehicle. The transfer table restricts possible
changes on the graph. It does
not add missing pathways. A direct walk, first boarding or final exit
is independent of a change restriction.

The [Rust itinerary adapters](advanced.md#choose-the-rust-itinerary-search)
retain passenger-specific rules on scheduled graphs with a positive
minimum or prohibition. Sampled time, fare and opportunity matrices
keep their physical transfer model. Check a proposed connection with
a detailed query before offering it to a passenger. See the [five-minute
transfer](accuracy.md#a-transfer-takes-exactly-five-minutes) at the boundary.

### Staying on board

An operator can split one vehicle journey into several GTFS trips.
[Linked trips](https://gtfs.org/documentation/schedule/reference/#linked-trips)
in `transfers.txt` describe what a passenger must do at the boundary.

| Type | Passenger action | Effect on the result |
| --- | --- | --- |
| 4 | Remain seated | Keep the current boarding, with one transit leg per trip ID |
| 5 | Alight and board again | Apply ordinary boarding permissions, walking limits, margins and fares |

A type 4 link can span different platforms. Only the original pickup and
actual exit require passenger access. Both vehicles must run on the
selected dates, pass the mode and accessibility filters and meet in
time. A delay can break the link. Midnight crossings between service
dates require [adjacent days](#overnight-trips). A shared `block_id`
alone does not authorize an in-seat connection.

A [deadline](http.md#bound-output-and-query-time) can interrupt
matching on the selected dates. Discard the interrupted result.
An interruption gives no evidence that a passenger must reboard.

For example, the [three-line fixture](../tests/linked.rs) leaves at
08:02, changes trip ID at 08:12:30 and again at 08:20, then arrives at
08:30. The rider stays on board for 28 minutes. The first change
includes 30 seconds at the station. The journey records one boarding,
zero transfers and three transit legs. A continuing leg carries
`staySeated: true` and `onboardDwellSeconds`, including zero. The gap
counts toward `ridingSeconds` once. The clock and duration of the leg
itself cover only the corresponding GTFS trip. A fare policy charges
the boarding.

`info.through_trips` and `info.required_reboardings` count scheduled
pairs before date filters. Each pair requires both trip IDs. Optional
stop and route selectors must agree with the endpoints. Frequency
templates lack a unique vehicle instance and are counted separately
in `info.unsupported_trip_links`. Ordinary transfers remain available.

**Analysis queries** (matrix, reach and accessibility) retain the
reference engine's physical transfer model. Check `info.transfer_rules`
and use detailed searches for passenger feasibility when these rows
exist. A graph build warns if the two models can differ.

### Matrix

```json
{"op":"matrix","date":20260715,"departures_s":[28500,28800],"origins":[[-77.05,38.9]],"destinations":[[-77.04,38.905],[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
```

The optional `mode` is `transit` by default, including walking. For a
static `walk`, `bike` or `drive` matrix send exactly one timestamp. Provide 1–4,096 points
per axis, 1–1,440 departures and at most 16 million cells in total.
`cell_budget` defaults to 65,536. It must fit one row and cannot exceed
262,144. The budget limits the logical output chunk. Resident network,
routing scratch space, transfer tables and client memory are separate.

When points and settings match, put the departure seconds in one
request. The engine can share street walks, timetable tables and
destination links even across small chunks. Transit requests with
several departures can keep up to 1 MiB of direct and platform access
data until the request ends. Rows beyond this limit are recomputed
in full. Each window retains its own search and draws. [Rust callers](advanced.md#reuse-a-transit-query-across-departure-times)
can also reuse the same data across origin ranges.

```json
{"type":"row","sample":0,"departure_s":28500,"origin":0,"percentile":50,"network_has_frequencies":false,"minutes":[15,35]}
{"type":"row","sample":1,"departure_s":28800,"origin":0,"percentile":50,"network_has_frequencies":false,"minutes":[null,null]}
{"type":"end","rows":2}
```

Rows preserve departure order, including repeated times. `sample` and
`origin` are zero-based. Columns stay in destination order. By default a single instant
with one draw yields P50 in whole minutes. `null` means unreachable
under the selected search. Zero is a valid duration. The frequency flag
applies to the whole network. Accept results only after an `end` with
the expected row count. Discard all rows of an interrupted or failed
request. A sink can abort library execution by returning an error.

In this source tree, unpriced matrices compare scheduled trips on
the same pattern for the earliest arrival at each stop. This can change
`matrix` and `accessibility` when a later vehicle arrives first.
The published 0.1.0 command can miss that vehicle. Frequency entries
still use sampled offsets even for `exact_times=1`. See
[the schedule checks](accuracy.md#choose-between-sampled-and-scheduled-times)
and use [journey rows](#journey-matrix) for specific trips.

#### Departure windows

```json
{"op":"matrix","date":20260715,"departures_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"sampling":{"window_minutes":10,"draws_per_minute":3,"percentiles":[10,50,90]}}
```

See [five departures and three percentiles](computations.md#sample-a-departure-window) on the demo graph.

Each departure starts an independent window of 1–180 minutes. Samples
start at that exact second and advance by 60 s within the same day.
On a network with headways, use 1–60 seeded draws per minute. Timetables
use one iteration per minute. Defaults are one minute, one draw and
`[50]`. Static modes require those defaults.

Ask for 1–5 distinct percentiles in 1–99. Rows are ordered by sample,
origin and ascending percentile. The row above produces three records
before `end`. Unreachable draws sort last and can produce a null upper
percentile. Both cell limits count all percentiles. A separate 64 MiB
budget bounds the array of stop durations across concurrent origins.
Reduce the number of threads, minutes or draws if this check fails.

### Journey matrix

Use `journey_matrix` for travel times at fixed departures or for the
latest departures that meet a set of deadlines. Each cell uses the same
search, transfer rules, clock, street limits and `policy` as a
[detailed route](#detailed-route). Choose [matrix](#matrix) for sampled
departure windows or percentiles. Use `route` to inspect the legs of a
particular result.

```json
{"op":"journey_matrix","date":20260715,"at_s":[30600,30601],"arrive_by":true,"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
```

The example has one origin and two deadlines. The first is too early
for the final walk. For the second, the latest departure is 28,738
(07:58:58), arrival is 30,601 (08:30:01) and duration is 1,863 seconds.

- `at_s` holds 1–64 service seconds. Use `arrive_by: true` for
  deadlines or omit it to fix each departure. Order and duplicates are
  preserved. Each search window must fit the configured clock.
- `mode` can be `transit` (default), `walk`, `bike` or `drive`.
  Each axis takes 1–4,096 points. Origins × destinations × clocks
  must fit 65,536 cells. The `cell_budget` defaults to 4,096, must hold
  all destinations and clocks for one origin and cannot exceed 65,536.
- Expect one `journey_row` per `origin` and then per `sample` (both
  zero-based). Each row echoes `at_s` and `arrive_by`. Its `cells` follow
  destination order. A final `end` counts rows, including empty results.

| Cell status | Meaning |
| --- | --- |
| `found` | Includes `departure_s`, `arrival_s`, `duration_s`, `walking_s`, `boardings` and `estimated`. Duration includes waiting en route and ends at actual arrival. |
| `estimates_required` | No strict journey exists. Allowing estimates would produce a result. |
| `unreachable` | No journey meets the constraints, including projection limits, even with estimates. |

The two missing statuses carry no times. Set `allow_estimates` to true
to include predicted and other qualified events in the search. Check
`estimated` on each result. A stay-seated change keeps the same boarding.
The [table exporter](export.md#journey-times) preserves every status.

Repeating a clock, origin or destination repeats its output position.
The original counts apply to every limit. Within a batch both journey
formats [share identical pairs and clocks](measurements.md#share-identical-journey-inputs).
A nearby point can have a different entrance or connector even if
it projects to the same street. When comparing several times, keep
the same points and input order to benefit from
[shared walks](measurements.md#reuse-walks-across-matrix-cells).
The network can retain one set of directed street projections and
walking times in memory. A new layout replaces it. See [process
isolation](../SECURITY.md) for sensitive locations.

#### Duration only

Use `journey_durations` with the same request fields when you need
elapsed seconds without the two clocks, walking time or boarding count.
The search, limits, ordering and strict estimate policy stay the same.

```json
{"op":"journey_durations","date":20260715,"at_s":[30600,30659],"arrive_by":true,"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91],[0,0]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
```

```json
{"type":"duration_row","origin":0,"sample":0,"at_s":30600,"arrive_by":true,"duration_s":[null,null],"estimated":[],"estimates_required":[]}
{"type":"duration_row","origin":0,"sample":1,"at_s":30659,"arrive_by":true,"duration_s":[1863,null],"estimated":[],"estimates_required":[]}
{"type":"end","rows":2}
```

The earliest feasible trip arrives at 30,601. The later deadline leaves 58 seconds
unused. Its duration stays 1,863 seconds. The other point is outside
this graph. Read each `duration_s` entry in destination order.

- A number, including zero, is a feasible duration. A destination index
  in `estimated` means the selected trip relies on an estimate.
- A null at an index in `estimates_required` means the strict search
  rejected the only available service. Other nulls mean unreachable.
- Both lists contain sorted, unique, zero-based destination indices
  within **this row**. Both are present even when empty. Check the
  terminal row count and discard incomplete output on error.

Rust callers receive a borrowed `DurationRow` of tagged
[`JourneyDuration` cells](../tests/journey_matrix.rs). The
[Python iterator](python.md#read-elapsed-seconds) and HTTP service
return the arrays above. [Table exports](export.md#journey-times)
store the status for each destination explicitly.

### Accessibility

```json
{"op":"accessibility","query":{"date":20260715,"departures_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.04,38.905],[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}},"opportunities":[[3,5],[0,1]],"cutoffs":[15,16,35,36]}
```

Supply a matrix query without `op`. Each of 1–16 opportunity columns
contains one finite nonnegative weight per destination. In this example
the first column might count jobs, the second libraries. The score for
each cutoff sums weights multiplied by the chosen decay. The default
uses travel times in seconds **strictly below** each cutoff. The example
gives `[0,3,3,8]` and `[0,0,0,1]`.

Compare the [five weight curves](computations.md#weight-the-destinations).
The optional `decay` object accepts these choices.

| `kind` | Rule and extra fields |
| --- | --- |
| `step` | Count all opportunities before the cutoff. |
| `exponential` | Cutoff is the half-life. Contribution is zero at 120 minutes and beyond. |
| `fixed_exponential` | Multiply by exp(−`rate` × seconds), 0 < `rate` < 1. Use `cutoffs: [0]`. |
| `linear` | Linear ramp centred at the cutoff. `width_minutes` is an integer from 0 to 59. |
| `logistic` | Median at the cutoff. 0 < `standard_deviation_minutes` < 120. |

Use 1–12 distinct cutoffs of 1–120 minutes except for fixed exponential.
Hard query limits apply before decay. Increase the journey horizon to
include the tail if needed. The output chunk budget must fit all columns,
percentiles and cutoffs for one origin.

Read `type: score` in sample, origin, opportunity and percentile order.
Indices start at zero. Each row gives `departure_s`, ascending `cutoffs`
and unrounded `values`. Unreachable or rejected destinations contribute
zero. An origin rejected by `max_snap_m` gets null values. Wait for
`end` with the row count, as for a matrix.

### Passenger assignment

Use `assign` with a [journey matrix](#journey-matrix) query and a
sparse list of demand. Each record selects one origin, one destination
and a clock by zero-based index. `sample` defaults to zero. `passengers`
is a positive finite weight. Times refer to the query's service date.

```json
{"op":"assign","query":{"date":20260715,"at_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"limits":{"walk_minutes":3,"trip_minutes":60,"rides":2}},"demand":[{"origin":0,"destination":0,"passengers":12.5}],"by_pair":true,"by_trip":true}
```

Consume `assignment_row` frames through the final `end`. This example
has one pair, two pattern segments, two run segments, three stops, two
line directions and one summary. The 12.5 passengers change once, giving
25 boardings. Omit `by_pair` and `by_trip` to skip those breakdowns.
The [assignment guide](assignment.md) explains the clocks, keys,
conservation checks and limits.

For [vehicle occupancy](assignment.md#check-vehicle-occupancy), supply
`capacity` on the same request. The following example sets 10 places
on R1 in direction 0 and 20 elsewhere. There is one overloaded run
segment with 2.5 passengers in excess. The two `trip` records include
`occupancy`. The `route` and `summary` records include `crowding` even
if you omit `by_trip`. No other fields or row counts change.

```json
{"op":"assign","query":{"date":20260715,"at_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"limits":{"walk_minutes":3,"trip_minutes":60,"rides":2}},"demand":[{"origin":0,"destination":0,"passengers":12.5}],"by_pair":true,"by_trip":true,"capacity":{"default":20,"rules":[{"kind":"route","feed":"fixture","route":"R1","direction":0,"capacity":10}]}}
```

### Frequency assignment

Use `assign_frequency` when passengers board the first suitable line.
Set `query.allow_estimates` to true. Each `at_s` starts a half-open
band of `window_s` seconds. The usual demand indices apply.
An arrival deadline, `by_trip` or `capacity` is invalid.

```json
{"op":"assign_frequency","query":{"date":20260715,"at_s":[28800],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"policy":{"board_slack_s":0,"transfer_slack_s":0},"limits":{"walk_minutes":3,"trip_minutes":60,"rides":2},"allow_estimates":true},"window_s":1800,"demand":[{"origin":0,"destination":0,"passengers":12}],"by_pair":true}
```

On the tutorial graph both services have one start in this half hour.
At half a headway per boarding the pair expects 1,800 seconds of waiting
and 3,302 seconds in all. Expect nine `assignment_row` frames and
`end`. The pair's `journey` contains mean durations and boardings,
without arrival or departure clocks. Each transit result is estimated.
The [worked example with competing lines](frequency-assignment.md)
uses this same request on a different network.

### Service and fleet

Use [service planning](service.md) to compare a line's frequency,
the number of vehicles on the road and the fleet assigned all day.

```json
{"op":"supply","date":20260715,"by":"route_direction","bands":[[28800,29700]],"route_filter":{"include":[{"feed":"fixture","route":"R1"}]}}
{"op":"fleet","date":20260715,"include_runs":true,"layover_s":60,"terminal_radius_m":0,"grid":{"start_s":28800,"end_s":30601,"step_s":300}}
```

Both queries require a service `date`. Set [`route_filter`](#select-transit-routes)
at the top level. Select a single date, even for departures after 24:00.
Each operation returns a stream with a terminal `end` and its row
count. If any selected template has just one call, a `kind: "excluded"`
record reports `single_calls` before the summaries. This count precedes
band selection and contributes one row to `end`. A missing timetable
fails. An inactive day produces no service bands and a zero network total.

**Supply.** Each `supply_row` of `kind: "band"` is a nonempty group.
Set `by` to `route_direction` (default), `route` or `pattern`.
Optional `bands` are disjoint [start, end) pairs of service seconds.
`band` indexes the input starting at zero. Omitting bands covers
the day. `layover_s` defaults to 600 per end for the cycle estimate.
The first example includes T1 at 08:00 and reports a 600-second median.

| Band fields | Interpretation |
| --- | --- |
| `feed`, `route`, `short_name`, `route_type`, `direction`, `pattern` | Feed, route and optional identifiers. Pattern positions are local to the graph. |
| `band`, `start_s`, `end_s`, `first_s`, `last_s` | Requested interval and actual first and last departures |
| `trips`, `headway_only`, `estimated`, `zero_duration` | Counts of departures, assumed headway times, qualified trips and simultaneous endpoints. Categories can overlap. |
| `mean_headway_s`, `max_headway_s`, `running_s` | Gaps or null for a single departure, then the p10, median and p90 of trip duration |
| `mean_distance_m`, `speed_kmh`, `vehicle_hours`, `vehicle_km` | Average length, speed, time and distance totals |
| `cycle_s`, `assumed_return`, `vehicles` | Optional cycle time, whether one direction was repeated and a cycle-based estimate |

**Fleet.** Each `fleet_row` has a `kind`. Set `include_runs` to true for
a `run` per departure. These precede summaries in departure order.
Each run names `feed`, `route`, `trip`, optional `block`, `from`, `to`,
`departure_s`, `arrival_s`, `vehicle` and one-based `order`. Flags
`linked`, `headway_only` and `estimated` describe how it was inferred.
The minimum inferred `layover_s` and the terminal grouping radius
`terminal_radius_m` both default to zero.

Each `summary` contains `feed`, `route`, the same trip counts as supply,
`linked`, distinct `vehicles`, `peak`, first `peak_s`, `running_s`,
`idle_s` and `conflicts`. Here `running_s` is a total in seconds.
The final summary covers the network and has a null route. Optional
`grid` samples [start_s, end_s) every positive `step_s` seconds.
Without it, `in_service` is empty. In the example the network has
two distinct vehicles, a peak of one and `[1,1,0,1,1,1,0]` in service.

See the [calculation rules and limits](service.md#check-uncertainty-and-limits)
before interpreting a headway-only result or summing route totals.

### Facilities and catchments

To choose sites, pass the **complete** cost request in `query`, including
its `op`. Supply one `matrix` departure and percentile, or one
`journey_matrix` departure or deadline. Multiple windows would mix
distinct decisions. Demand weights follow the origins. Supply, capacities
and existing site indices refer to the destinations. Indices start at zero.

```json
{"op":"facilities","query":{"op":"journey_matrix","date":20260715,"at_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}},"demand":[100],"model":{"kind":"max_cover","count":1,"cutoff_s":2101,"exact_node_limit":100}}
{"op":"catchment","query":{"op":"matrix","date":20260715,"departures_s":[28500],"origins":[[-77.05,38.9]],"destinations":[[-77.04,38.905],[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}},"demand":[100],"supply":[30,60],"cutoff_s":900}
```

The detailed journey takes 2,101 seconds. A standard of 2,100 seconds
would leave this origin uncovered. The second example uses minute
costs. Its first site is within the inclusive 900-second threshold.
Its second site has 60 unused units.

| `model.kind` | Required fields | Optional controls |
| --- | --- | --- |
| `max_cover` | `count`, `cutoff_s` | Positive `capacity` per destination, or `exact_node_limit` for a proof with at most 64 candidate sites |
| `set_cover` | `cutoff_s` | `share` of total demand in (0, 1], default 1 |
| `p_median` | `count` | Minimize demand-weighted minutes |
| `p_center` | `count` | Minimize worst minutes |

`count` is an upper limit from 1 to 4,096. Only the capacity model
can reuse candidate sites. `existing` is a list of distinct sites
already open. Leave at least one candidate. `improve` defaults to
true and enables local improvements where applicable. An exhausted
exact search returns an error. Read `exact_nodes` to distinguish a
completed proof from an ordinary heuristic run.

Both operations return a single record. Check `costs.resolution_s`
and the `reachable` and `missing` pair counts. A detailed study uses
journey `duration_s`, including onboard and transfer waits. It counts
estimated pairs and fails if a strict call would require estimates.
A sampled study reports `network_has_frequencies` and retains the
matrix's whole minutes. It cannot certify a boarding or cutoff to
the second. A row with no reachable site contributes no coverage.

A facility plan reports `sites`, `marginal` gains, `objective`,
`greedy`, `nearest` and `nearest_s`. `upper_bound` applies to maximum
coverage. Nearest assignments ignore capacity and the coverage cutoff.
Use `served` and `flows` for actual capacitated allocations. The
catchment result contains the `index` per origin, `ratio` and
`catchment_demand` per site and `unreached_supply`. Weights must be
finite and nonnegative. `decay` uses the accessibility choices.
Use a positive `cutoff_s` or zero for fixed exponential. Step decay
includes the cutoff. See the [worked example](facilities.md).

### Reach

```json
{"op":"reach","mode":"transit","origin":[-77.05,38.9],"date":20260715,"at_s":28500,"cutoffs":[5,20,40],"zoom":12}
```

[Compare three cutoffs](computations.md#map-reachable-areas) on the same grid.
This departure query builds one travel-time surface, then traces cumulative
contours. It accepts matrix `sampling` and `limits`. The snap limit applies
only to the supplied origin. An unlinked or rejected origin is an error.
Use 1–12 distinct, positive minute cutoffs within the mode's time limit.
Zoom ranges from 9 to 12 and defaults to 10. The full street envelope
must fit 1,048,576 cells and 8,388,608 cell–percentile–cutoff combinations.

The response has `type: reach`, `snap`, `zoom`, grid `width` and `height`.
Save `collection` as a GeoJSON FeatureCollection. Features use ascending
percentiles then descending cutoffs. Each geometry is a MultiPolygon in
longitude, latitude order, or null if empty. Shells wind counterclockwise
and holes clockwise. `collapsed_rings` counts zero-area retracings removed
on plateaus. Validate geometry before topological operations in a GIS.

Contours interpolate between Web Mercator pixel centres in whole minutes,
using values below each cutoff. The grid clips areas near the boundary and
can miss a narrow corridor. Use a point query for an individual address.

### Inspect a graph or a trip

```json
{"op":"info"}
{"op":"alerts"}
{"op":"timetable","date":20260715,"feed":"fixture","trip":"T1","interpolation":"distance"}
```

`info` returns counts, the file format and the exact feed keys. Lookup
uses the raw trip ID within a feed. `schedule` is null when that vehicle
does not run on the chosen date. Calls remain in stop order, including
repeat visits. The original GTFS `stop_sequence` identifies the call,
including nonconsecutive values and zero. Synthetic lines are numbered
from one in travel order. For `service_day` the integer clocks are seconds from
midnight and can exceed 86,399. For `template_offset` the times are
offsets from the template's **first departure**, as specified for
[GTFS frequency periods](https://gtfs.org/documentation/schedule/reference/#frequenciestxt).
A vehicle arriving two minutes early at its first stop has an arrival
offset of −120 and a departure offset of zero. For an exact period
starting at 08:00, it leaves at 08:00. Read `periods` before using a
template. A non-exact period describes headways only.

`info.profile` records the [access profile](stations.md#choose-a-profile).
`pathways` counts declared edges, `station_connectors` counts inferred
connections and `unpriced_pathways` counts excluded paths without a usable
cost. Timetables include `wheelchair_accessible` for the vehicle and
`wheelchair_boarding` on individual calls when declared. Transit legs
also distinguish boarding and alighting. Missing declarations are unknown.

### Find stops and lines

With the transfer example, find stop X, then list R1 and R2 one page
at a time. The last request looks up stops for R2 within a map area.

```json
{"op":"stops","text":"transfer","date":20260715,"near":{"point":[-77.04,38.905],"radius_m":500}}
{"op":"routes","feed":"fixture","stop":"X","mode":"BUS","date":20260715,"max_results":1}
{"op":"routes","feed":"fixture","stop":"X","mode":"BUS","date":20260715,"max_results":1,"after":{"feed":"fixture","id":"R1"}}
{"op":"stops","feed":"fixture","route":"R2","bbox":[-77.05,38.9,-77.03,38.91]}
```

Each operation emits one record. The array has the name of the
operation. `next` is null on the last page. Keep exact `id` values
scoped by `feed`. The [catalogue](catalogue.md) describes the filters,
distance order, repeated stops, trip counts and cursor validity.
`info.dropped_trips` reports static import exclusions per feed across
all dates. Review these counts before interpreting missing lines.

### Check departures and arrivals

Ask for pickups or drop-offs at one stop. In the demo, T1 reaches X at
08:10 and T2 leaves it at 08:15. These two calls leave five minutes
between vehicles.

```json
{"op":"stop_board","date":20260715,"feed":"fixture","stop":"X","event":"arrival","start_s":29400,"end_s":29701}
{"op":"stop_board","date":20260715,"feed":"fixture","stop":"X","start_s":29400,"end_s":29701}
```

Use the raw GTFS `stop` ID in its `feed`. `event` defaults to
`departure`. A departure needs permitted pickup and a later stop.
An arrival needs permitted drop-off and an earlier stop. Each visit to
the same stop on a loop has its own `stop_sequence`. Cancellations,
skipped calls, calendar exceptions and the graph's access profile apply.
An unknown stop or feed is an error. A known stop can have zero entries.

The interval includes `start_s` and excludes `end_s`. Supply both,
with `0 <= start_s < end_s <= 172800`. By default only the requested
service date is searched. Set `adjacent_days` to true for [nearby
dates](#overnight-trips) on the same elapsed clock. Each row gives
`service_date` and the offset `service_offset_s` from the anchor. To
recover the original service clock, subtract that offset from `time_s`.

| Service | `time_s` | `period` |
| --- | --- | --- |
| Timetabled vehicle | Pickup or drop-off second | null |
| Exact frequency | One row per matching second of departure or arrival | Full interval at this stop, `exact` true |
| Headways only | null | One row per overlapping interval with `headway_s` and `exact` false |

Periods include the time to this stop and can extend outside the query.
With `allow_estimates` false (default), the board excludes non-exact
periods and events with limited timing evidence. Opt in to see predicted,
conditional, interpolated and other estimated events, including
[real-time updates](realtime.md). The optional `interpolation` setting is
`distance` or `equal_stops`. Read `estimated` and `evidence` on each row.
A headway is never a promise that a vehicle leaves at a specific time.

`entries` contains up to `max_results` rows (1–4096, default 50).
The first eligible second in the window sorts first. Ties use route ID,
trip ID, stop sequence, service date and period order. `matched` counts
eligible rows before the limit, `excluded_estimates` counts rows left
out by the timing policy and `truncated` indicates omitted results.
These are platform events. To check a specific connection, use
[route](#detailed-route) with the walking and transfer rules.

### Find a station path

```json
{"op":"station_path","feed":"fixture","from":"A","to":"B","step_free":true}
```

This pair is connected by buses but has no indoor path. The result
has `type: station_path` and `path: null`. The [station example](stations.md)
shows a successful lookup, the optional `pathway_timing` setting and the `stationSteps`
that appear on walking legs. A request can tighten station restrictions
for a lookup. To apply a profile to complete trips or matrices, build
with `--profile step_free` or `--profile wheelchair`.

### Check projections

```json
{"op":"snap","mode":"walk","points":[[-77.05,38.9],[0,0]]}
```

`projections` contains the street point and `gap_m` or null for each input.
Transit projects on foot. Each route also returns both `snaps` even
if the line cannot be drawn. A connector does not prove that the gap is
walkable. `max_snap_m` can exclude a whole matrix row or column.
On a [one-way footway](stations.md#enter-and-leave-a-one-way-footway),
only the end vertices compete with nearby two-way projections. A
two-way projection wins an equal-distance tie. Direction still applies
to the street path between the selected points.

See [how the off-street walk changes a departure](computations.md#link-a-point-to-a-street).
Timed projections in `route`, `plan`, `via` and `stop_access` also
give `connector_ms`. This is the estimated walk between a coordinate and
the street in isolation. For distinct endpoints using a street connector
this cost is included, even on one edge or when geometry is omitted.
When a passenger starts or ends directly at a [mapped entrance](stations.md#start-at-a-known-entrance),
the corresponding journey snap reports `at_entrance: true` and zero
connector time. The street point and gap still describe the projection.
A rejected projection still reports its estimated cost. Raw `snap`
has no timing policy and omits the field.

When the input coordinates are exactly equal, a valid detailed
journey has zero seconds and metres. Its single street leg has no
path or connector, and `omitted_walk_shapes` stays empty. Both snaps
still describe the projection. Invalid service queries, missing street
links and `max_snap_m` exclusions keep their normal behavior. Sharing
a projection alone does not make two points equal. This applies to
`route`, `plan`, the legs of `via`, `journey_matrix`, `journey_durations` and
`assign`.
The sampled `matrix` retains its separate network cost model.

Use `gap_m` for the straight-line distance check. The clock uses
the router's fixed-point distance and the requested walking speed,
including for the off-street part of a bicycle or car trip. Default
timing floors that cost to whole seconds. A precision walk with
`walk_intersections` accumulates milliseconds and rounds the whole
leg once. Subtracting a separately timed connector from a rounded
journey can therefore differ from a street-only query by a second.

### Walk to or from stops

Use `stop_access` to check the first or last walk in a journey. On the
demo graph both examples reach one stop in one second. The first finds
Alpha before boarding and the second finds Bravo after alighting.

```json
{"op":"stop_access","point":[-77.05,38.9],"walk_minutes":5}
{"op":"stop_access","point":[-77.03,38.91],"direction":"from_stops","walk_minutes":5}
```

Only `point` is required. Set `direction` to `to_stops` (default) or
`from_stops`. A one-way gate can change the answer. Supply `walk_minutes`
(1–240, default 20), `walk_kmh` (0.1–12, default 3.6), `walk_intersections`,
`stairs_time_factor`, `pathway_timing`, `exact_entrances`, `subway_access_s`, `osm_boarding_links` and
`max_snap_m` at the top level.
Use the same settings as the [journey](#detailed-route) for a comparison.
Walking limits include the last full second.

The single `stop_access` record includes the direction, `snap` and a status.
The optional `at_entrance: true` belongs to each stop that uses a
direct station walk. Those walks incur no cost for the shared snap.

| Status | Meaning |
| --- | --- |
| `connected` | A street was found. There may be no stops within the time budget. |
| `unlinked` | No eligible street within 1,600 m. The projection is null. |
| `beyond_limit` | The street lies beyond `max_snap_m`. The projection is still available. |

`matched` counts all reachable stops on a transit pattern. `stops`
returns the first `max_results` (1–4096, default 100), sorted by
`seconds` then the full `feed:id` in UTF-8 byte order. `truncated`
indicates omitted rows. The cap never limits route planning.
The feed and local ID are separate fields. A local ID may contain colons.

Each row includes `name`, `point`, `seconds`, `allowance_s`, `mapped_station`
and `wheelchair_boarding`. The station allowance is **already included**
in the seconds. Mapped stations use their [directed pathways](stations.md).
The walk excludes boarding margins and waiting. An unknown wheelchair
declaration is null. Reachability alone cannot tell you whether a
vehicle stops here today, permits pickup or has space for a wheelchair.
Graphs without GTFS return an error.

### Detailed route

```json
{"op":"route","date":20260715,"at_s":30601,"arrive_by":true,"origin":[-77.05,38.9],"destination":[-77.03,38.91],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
```

Use `mode` equal to `transit` (default), `walk`, `bike` or `drive`.
A street-only graph works for all three street modes. Bike and car
trips use the trip budget. Bicycle leg times include any dismounts.
`arrive_by` defaults to false. A successful response has `type` equal to
`route`. A null `candidate` means the search found no journey. Otherwise
the object contains

- `departure_s` and `arrival_s`, local seconds for scheduling.
- `journey`, the [typed journey](../src/model.rs)
  with clock date, departure and arrival strings, integer seconds and
  ordered legs. A wait precedes its ride. Optional fields without evidence
  remain absent or null. Use scoped IDs to disambiguate feeds.
- `estimated` is true if a ride depends on an expected frequency wait,
  missing source clock, approximate timepoint, simulation or conditional
  stop. Search excludes these by default, keeping later published
  alternatives. If only estimates exist, the request returns an error.
  Opt in with `allow_estimates`. This flag describes the timetable only.
  Each ride carries its service key, headsign and stop names when supplied.
  Read `quality.board`, `quality.alight` and `quality.expected_wait` to
  distinguish a copied clock from an interpolated time or headway.
- `modes`, the ordered original mode names.
- `omitted_walk_shapes`, zero-based leg indices with missing or inconsistent
  walking shapes. Distance may be absent after clipping. Treat all walk
  shapes as unverified, including any separately reported endpoint connector.

The optional route `policy` object changes detailed searches only.

| Field | Default | Meaning |
| --- | ---: | --- |
| `interpolation` | `distance` | Use distance between calls for missing clocks, or `equal_stops` for whole seconds per hop with the remainder on the last hop. |
| `frequency_wait` | `half_headway` | [Estimate a wait](#frequency-waits) from half an interval or reserve a full interval with `full_headway`. |
| `board_slack_s` | 61 | Minimum wait to the first scheduled departure, inclusive. |
| `transfer_slack_s` | 61 | Minimum wait after reaching the next boarding stop. |
| `transfer_slack_mode` | `after_walk` | Start the margin after walking or use `after_minimum` to also wait for the [GTFS minimum](#calendars-and-transfer-rules). |
| `subway_access_s` | 0 | Add this many walking seconds per street connection at dedicated metro stops, within the walking limit. |
| `osm_boarding_links` | false | Experimental. Waive the metro allowance on an unambiguous nearby OSM reference. |
| `walk_intersections` | false | Route walks with angular delay and a 15-second signal allowance. Check transfer paths on the streets. |
| `pathway_timing` | `per_step` | Choose a [GTFS station clock](stations.md#choose-how-station-walks-are-timed). The other values are `walk_speed` and `otp`. Use walk or transit mode. |
| `exact_entrances` | `false` | For transit, also search [direct station walks](stations.md#start-at-a-known-entrance) from or to an exact mapped entrance. Street coverage and snap limits still apply. |
| `stairs_time_factor` | 1 | Multiply walking time on fixed outdoor or indoor OSM steps by a factor from 1 to 10 inclusive. |
| `prefer_less_walking` | `false` | [Minimize walking on ties](#prefer-less-walking) after time and boarding count. |
| `direct_walk_s` | unset | Set an independent direct walk limit in seconds, up to the total journey horizon. Access, transfers and egress keep their own limit. |

A same-stop change does not cross the street.
A walk between metro stops has two street connections.

Detailed searches include the last permitted second of each access
and egress leg. A 60-second walk fits a one-minute limit. A 61-second
walk does not. Search continues across all stops inside the budget,
even if hundreds of nearer stops have no usable departures. For
transfers, the stored distance must fit the walking budget at the
requested speed and the final leg must fit the time limit. Both
limits include equality.

With `walk_intersections`, the angular delay at a real street junction
is the smaller turn in degrees divided by 20 and by walking speed in m/s,
with millisecond resolution. Round each edge and turn up to a millisecond,
carry the fraction through the walk and round the completed leg up to
whole seconds. Include the two endpoint gaps once. The signal allowance uses OSM
`crossing=traffic_signals` at street vertices. A vehicle light alone
does not impose a pedestrian stop. A stop connector has no
turn angle. Transfer walks use the same path for timing and drawing,
subject to the original 1 km transfer graph. The transfer time respects the lower bound for the requested walking
speed and station clock. A lift or timed path can be faster than a
street walk covering its horizontal span. Matrix samples
remain independent of these detailed rules.

Use `stairs_time_factor` with `walk` or `transit` in `route`, `plan`,
`via`, `journey_matrix` and `journey_durations` under `policy`. With a
factor above 1,
`info.osm_stairs` must be true. Rebuild older graphs to recover the
missing tags. The multiplier applies in both directions to the portion
of a `highway=steps` way you traverse when `conveying` is absent or
`no`. It leaves physical distance, straight connectors, intersection
delays and GTFS Pathways unchanged. A factor above 1 also checks
selected transfers on the street network. Per-edge rounding or a
different path can change the walk even if the final route avoids
steps. See the [transfer example](stations.md#allow-more-time-for-stairs).

Return journeys use the same [service clock](#overnight-trips). Check
the actual detailed legs for all planned connections and deadlines.

The experimental boarding rule requires one OSM `railway=station` node
with `subway=yes` or `station=subway` within 250 m. A component of
its semicolon-separated `ref` must match the GTFS stop code or stop
ID. Conflicting matches preserve the access allowance. Inspect
`metro_node` in a timetable call. The street connector remains in the
route. A matching identifier does not establish a physical passage.

### Frequency waits

A [GTFS period](https://gtfs.org/documentation/schedule/reference/#frequenciestxt)
with `exact_times=1` encodes a timetable. Journey searches select the next
departure at or after readiness and strictly before the period ends.
The first departure is the reference for all stop offsets, including
when the vehicle waits at its first stop. The [sampled matrix](accuracy.md#an-exact-frequency-is-still-sampled)
uses its own draw policy.

For a service without fixed times, set `allow_estimates` to true.
The field `policy.frequency_wait` selects one of two assumptions.
Let `A` be the second the passenger reaches the stop and `R` the
earliest scheduled boarding allowed by the applicable slack and
transfer rules. Shift the period start `S` and end `E` to the boarding
stop. The headway `H` and all clocks are in seconds.

| Rule | Boarding estimate | Period check |
| --- | --- | --- |
| `half_headway` | `max(A, R - 1, S) + floor(H / 2)` | At or before `E` |
| `full_headway` | `max(S, R + H)` | Strictly before `E` |

The default retains the historical one-second offset and inclusive
end for estimates. The full rule reserves an entire interval after
readiness. Someone waiting early enough may take the first departure
at `S`, so this rule can yield an earlier estimate near opening.
The engine considers all periods and prefers a scheduled departure
on a tie. Neither estimate guarantees service or accounts for crowding.

With the synthetic `headway_dwell.zip` and `grid.osm.pbf` this
[example](computations.md#estimate-a-wait-between-vehicles) reaches
the destination at 08:15:02. `quality.expected_wait` is true on
the ride and `quality.frequency_wait` records the chosen rule.
Scheduled legs omit the latter field. Disallowing estimates excludes
unscheduled periods under both rules.

Use the same policy for `route`, `plan`, `via`, `journey_matrix`,
`journey_durations` and the nested `assign` query. Arrival deadlines use repeated forward
searches under the same policy. This setting leaves the random draws
of `matrix`, fleet projections and stop boards unchanged.

### Prefer less walking

For a single fastest transit journey, set
`policy.prefer_less_walking` to `true`. A deadline still maximizes
departure first. At the selected departure the order is earliest
arrival, fewest boardings, then fewest seconds on foot. A direct
walk has zero boardings. A longer wait can replace walking or time
on the vehicle. Check `journey.waitingSeconds` alongside
`journey.walkingSeconds`. The timing of each leg remains explicit.

Run the [two requests](../examples/walk-ties.ndjson) on a graph built
from `grid.osm.pbf` and `loop.zip` in the [fixtures](../tests/fixtures).
The origin is beside a stop that the vehicle visits after its first
call. Both journeys leave the origin at 07:30:00.

| Preference | Board at | Walk s | Wait s | Ride s | Arrival |
| --- | --- | ---: | ---: | ---: | --- |
| Off | 08:00:00 | 1,426 | 375 | 1,200 | 08:20:01 |
| On | 08:04:00 | 2 | 2,039 | 960 | 08:20:01 |

The preference applies to `route`, `plan` with one result and the
[detailed journey matrices](#journey-matrix). Multi-option plans
already compare walking as a separate objective. Neither option
relaxes pickup rules or allows estimates on its own. If estimates
are enabled, a different ride can change the estimate flag. Keeping
more paths to compare can [increase search cost](measurements.md#measure-walking-ties).
The setting requires transit mode.

### Compare alternatives

```json
{"op":"plan","max_options":5,"query":{"date":20260715,"at_s":28500,"origin":[-77.05,38.9],"destination":[-77.03,38.91],"limits":{"walk_minutes":60,"trip_minutes":60}}}
```

`query` accepts the route fields without `op`. Choose 1–16 options.
One returns the fastest. Larger requests compare time, transfers and
walking at one-second resolution, then truncate in duration order.
The response contains `candidates`, possibly empty. For a deadline,
choices all leave at the latest feasible instant. An earlier departure
may yield other tradeoffs.

### Sample a journey window

Use `journey_window` when you can leave at several times or have a
range of acceptable arrival deadlines. Use [`plan`](#compare-alternatives)
for several tradeoffs at one clock. A window takes the fastest journey
at each **sampled** clock. It makes no claim about times between samples.

```json
{"op":"journey_window","query":{"origin":[-77.05,38.9],"destination":[-77.03,38.91],"date":20260715,"at_s":28737,"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}},"through_s":28739,"step_s":1,"max_results":3}
```

On the [example graph](first-journey.md), the first two departures
can catch the same vehicles. The third misses the first bus.

| Sample | Result | Returned itinerary |
| --- | --- | --- |
| 07:58:57 | Found, rank 1 | Same rides as the next sample |
| 07:58:58 | Found, rank 1 | Leave at 07:58:58 and arrive at 08:30:01 |
| 07:58:59 | Unreachable | None |

All four fields are required. Supply a [route](#detailed-route) as
`query` without `op`. Start at `query.at_s` and add a positive
`step_s` in whole seconds until the next sample would exceed
`through_s`. An unaligned end adds no sample. Both ends must admit
the full trip budget on the requested [service clock](#overnight-trips).
Use at most 256 samples and set `max_results` between 1 and 16.
With `arrive_by: true`, the clocks are increasing arrival deadlines.

The response echoes the grid as `from_s`, `through_s`, `step_s`,
`arrive_by` and `max_results`. Read `samples` in ascending clock
order. Each `status` is `found`, `unreachable` or `estimates_required`.
Only a found sample has a one-based `rank`. The rank refers to the
entire list of `distinct` winners. If `truncated` is true, ranks above
`max_results` have no itinerary in this response.

Two samples share a choice when they use the same sequence of vehicles,
boarding and alighting positions and stay-seated connections. Different
departures on an exact frequency template count separately. On a
[headway estimate](#frequency-waits), a different expected boarding
time on the same template cannot identify another vehicle. Direct
travel contributes at most one choice.

For departures, rank by earliest arrival then latest departure. For
deadlines, rank by latest departure then earliest arrival. Break ties
by boardings, walking seconds and sample order. The first occurrence
of each sequence in that ordering represents its group. Each entry
in `choices` has the representative sample's `at_s` and a full
`candidate`. Use `candidate.departure_s` to replay the trip. It can
differ from the sample on a deadline. See the [Python example](python.md#compare-departure-times)
and [cost comparison](measurements.md#compare-journey-windows).

### Visit a sequence

```json
{"op":"via","query":{"date":20260715,"at_s":30601,"arrive_by":true,"origin":[-77.05,38.9],"destination":[-77.03,38.91],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":1}},"visits":[{"point":[-77.04,38.905],"stay_s":210,"start_from_s":29410,"start_by_s":29420}]}
```

Supply one route query without `op` and 1–32 visits in fixed order.
The inclusive bounds apply to the **start** of a visit, in local
seconds. Omit a bound to use the start or end of the service day.
`stay_s` defaults to zero. A stay must end the same day. Optional
`endpoint_walk_s` overrides `direct_walk_s` on the first and last
journeys only. Trip, walk and boarding limits reset after each visit.
An interchange within a single journey is not a visit.

Forward search starts each visit at the earliest allowed time on
arrival. Deadline search works backwards with the latest allowed
start that leaves time for the full stay. The example visits X
from 08:10:20 to 08:13:50, then waits eight seconds before leaving.

The response has `type: via`. A successful `trip` contains ordered
`segments` (route candidates), `visits` (arrival, start, end and
departure seconds), overall bounds and an estimate flag. Time gaps
before and after a stay are separate from in-journey waits. A null
trip means this policy could not connect all visits. It does not rule
out a solution with a different departure, a different order or
discretionary waiting. No visit is reordered, dropped or shortened.
Each individual route window must fit within the configured query clock.

### Errors

A `type: "error"` record ends one failed request. The process
continues after a bad line. In a development build, a malformed
request such as `{"op":"info","extra":true}` returns this line.

```jsonl
{"type":"error","message":"invalid request or unknown field","code":"invalid_query","recovery":"Check the operation, fields, types and size of the request."}
```

Read `code` when present. Domain errors, such as a search requiring
permission to use estimates, can still have just `type` and `message`.
Do not parse message text. Discard partial results on any failure,
including a missing final record. An unreadable graph, build failure
or broken output pipe stops the command. See the [exit codes and
recovery steps](installation.md#recover-from-a-failed-request).
