# Journey accuracy and transfer timing

A trip can disagree with another planner even when both read every
published clock correctly. An extra second reaching a platform can change
the vehicle, the transfer and the destination arrival. Compare the
physical path, stop events and routing objective separately.

## Check a scheduled trip

<picture>
  <source media="(max-width: 640px)" srcset="assets/transfer-narrow.svg">
  <img src="assets/transfer.svg" alt="R1 leaves Alpha at 08:00 and reaches Transfer at 08:10. After five minutes R2 leaves at 08:15 and reaches Bravo at 08:30.">
</picture>

The [example](../examples/transfer.ndjson) uses three stops. Solid
segments are scheduled rides. Dashed segments are time at a stop before
boarding. Read local time along the clock axis and stop names along
the other. The plot excludes street connectors.

| Event | Local clock | Constraint |
| --- | --- | --- |
| Latest feasible start | 07:58:58 | One second of access plus a 61-second boarding margin |
| R1 boards at Alpha | 08:00:00 | An exact margin is allowed |
| R1 arrives at Transfer | 08:10:00 | R2 uses the same stop |
| R2 boards at Transfer | 08:15:00 | The five minutes include the transfer margin |
| R2 reaches Bravo | 08:30:00 | One more second to the destination |
| Deadline | 08:30:01 | Inclusive |

Run `./scripts/demo`. Check both the forward result and the deadline.
The [exhaustive test](../tests/routing.rs) tries every permitted starting
second. The analysis matrix reports 35 whole minutes for a 07:55 start.
That cell alone cannot prove this deadline.

### Audit the vehicles in a reply

Use the original GTFS ZIP files from one static build. Pass only `route`
and `plan` replies to the [source checker](../scripts/audit_rides.py).
It reads one response per line. To check the two directions of the
example, run the following from the repository root.

```sh
cargo build --locked
D=$(mktemp -d)
mkdir "$D/transfer"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/transfer/"
target/debug/viafold build "$D/transfer" "$D/example.viafold"
tail -n 2 examples/transfer.ndjson | target/debug/viafold stream "$D/example.viafold" |
  uv run --no-project --python 3.13 python -IB scripts/audit_rides.py "$D/transfer"
```

The example produces two replies, two journeys and four scheduled
rides with zero mismatches. Feed keys, local IDs and coordinates stay
out of the report. Each ride must have an active service, the reported
route and trip, an ordered pair of permitted calls and compatible clocks.
On a loop, one pair must explain both ends on the same vehicle. The
checker verifies through-trip ID pairs and the service-day offset,
including changes in UTC offset at local noon.

- `scheduled` and `exact_frequency` distinguish a timetable from an
  exact departure grid. `headway_estimate` only confirms a compatible
  template and period. It cannot certify the wait or a real vehicle.
- Counts of missing source events are separate from ride counts.
  `copied` checks the other clock at the same stop. `equal_stops`
  recomputes whole seconds per hop. `distance` checks **only the
  interval** between timed calls. It does not recompute the geodesic.
- A mismatch gives exit status 1. Incomplete input, a live prediction,
  a scenario, a missing feed or a run with no transit legs gives
  status 2. Use trusted, validated archives. The checker retains
  distinct ride keys and their source calls. Split large studies into
  batches to bound memory.

This check cannot establish optimality or street feasibility. Compare
the walks, transfers and [request horizon](#check-the-request-horizon)
separately. The [fixture tests](../scripts/test_audit_rides.py) include
wrong clocks, feed collisions, date exceptions and headway boundaries.

### Verify the last departure

Work backwards from the example's deadline. Subtract the last walk
to get 08:30:00 at Bravo. R2 is on time. Subtract 61 seconds from
its 08:15 departure and a connecting vehicle must arrive at Transfer
by 08:13:59. R1 arrives at 08:10. Its 08:00 departure leaves enough
time to start walking at 07:58:58.

The [reverse scan](../crates/kernel/src/options/search/reverse.rs)
predicts this cutoff. Transfer restrictions, a slower street crossing
or a fare constraint can rule out a vehicle. Viafold runs the full
forward search at 07:58:59, then at 07:58:58 when the later departure
fails. If 07:58:58 works, its labels also supply the complete path.
A feasible departure and a failed search one second later prove the
cutoff when a traveler can wait.
[Boundary tests](../crates/kernel/src/options/deadline.rs) also cover
predictions that are early, late or unavailable.

In a [journey matrix](protocol.md#journey-matrix) several origins can
share one reverse scan. At Transfer, an incoming ride at 08:13:59
still qualifies for the 08:15 bus. A ride at 08:14:00 is too late
unless there is another way to finish. Viafold keeps the latest
usable time over all such alternatives. A complete row can exclude
a late connection. The forward search decides whether a connection
that remains is feasible. [Tests](../crates/kernel/src/options/search/reverse/tests.rs)
compare the selected steps with those from a search without these limits.

### Check a continuation in reverse

A late inbound can be the only trip that continues on another line.
In the [three-line example](protocol.md#staying-on-board), the last
vehicle reaches the platform at 08:30:00. One second of egress makes
08:30:01 feasible. The 08:02:00 pickup, a 61-second passenger
margin and one second of access give 08:00:58 as the latest start.
Leaving one second later misses that pickup. No intermediate margin
is due at 08:12:30 or 08:20:00.

[Regression cases](../tests/linked.rs) repeat the search after a
cancellation, a delay that leaves exactly zero seconds between
trips, a delay one second longer and a change of service date.
Each matrix clock is checked against the detailed trip and forward
searches at the proposed second and its successor. A type 5 link
always requires another boarding.

### Invert a frequency period

In a [frequency period](protocol.md#frequency-waits) let `a` and `b` be
the start and end, `h` the interval and `u` the latest template start
that can reach an exit. All quantities below use seconds. Express
them at the template origin first. Add the departure offset at the
actual pickup stop at the end.

| Service | Last usable readiness before subtracting the passenger margin |
| --- | --- |
| Exact grid | Let `c = min(u, b − 1)`. Require `c ≥ a`. Use `a + floor((c − a) / h) × h`. |
| Full wait | Require `c ≥ a` with the same exclusive end. Use `c − h`, which may precede the start of service. |
| Half wait | Let `c = min(u, b) − floor(h / 2)`. Require `c ≥ a`. Use `c + 1` with a positive margin and `c` with zero margin. |

For a half wait, the forward clock starts at the latest of arrival,
the last second excluded by the margin, and the period opening.
That explains the one-second adjustment. When the first margin
is zero and the transfer margin is positive, a cached first-boarding
clock may be a second too early for a transfer. Allow that second
in the rejection test. The forward search still applies all margins.
The [inverse tests](../crates/kernel/src/options/search/reverse/headway.rs)
check each possible arrival in a small range, including odd intervals
and both endpoints. Strict queries skip estimated periods entirely.

## Choose between sampled and scheduled times

Use `matrix` for whole-minute distributions over departure windows.
`accessibility` scores the resulting cells. For a particular departure,
use [`route` or `journey_matrix`](protocol.md#journey-matrix) to find a
journey. For fixed-time accessibility, [request elapsed seconds](protocol.md#duration-only)
and sum the weights of destinations within the chosen limit. Check
missing results and estimates separately. Taking a percentile across
departure times answers a different question.

The original checks below used the macOS arm64 command from
`9869020`. The source tests identify changes since 0.1.0.
Each starts at 07:55 on 15 July 2026 on the
[example grid](../tests/fixtures/grid.osm.pbf), with up to five minutes
of walking per leg, a 60-minute trip limit, one departure and one draw.
The differences exceed minute rounding.

### A later vehicle arrives first

The [overtaking fixture](../tests/fixtures/overtaking.zip)
contains two weekday trips on R1 in direction 0. Both call at
A, X and B, with identical arrival and departure at each call.
Allow one boarding. Start at A and ask for both X and B.

| Trip | A | X | B |
| --- | --- | --- | --- |
| Earlier departure | 08:00 | 08:10 | 08:30 |
| Earlier arrival | 08:05 | 08:12 | 08:20 |

| Calculation at 07:55 | To X | To B | One opportunity at B within 28 minutes |
| --- | ---: | ---: | ---: |
| Sampled matrix and accessibility in 0.1.0 | 15 min | 35 min | 0 |
| Same calls in this source tree | 15 min | 25 min | 1 |

The [scheduled scan](../crates/kernel/src/transit/raptor/scheduled.rs)
keeps the first vehicle for X. A second group supplies the faster
arrival at B. The [test](../tests/reference/schedules.rs) enumerates
every eligible ride. It also checks the seconds around the last
boarding opportunity, repeated requests, predictions, cancellation
and graph reload. At both 07:58:58 and 07:58:59, B now takes 21
whole minutes. Only the earlier request can still board the first bus.

At 07:55, `route` and `journey_matrix` arrive at B at 08:20:01
including the last walk. `journey_durations` returns 1,501 seconds.
These detailed calls are unchanged. Keep the published route identities
in a real feed. To repeat a study that used the earlier scan, use
[0.1.0](../RELEASES.md) and its original inputs. See
[the checks on three networks](measurements/matrix-schedules.md).

### An exact frequency is still sampled

Use the [exact frequency fixture](../tests/fixtures/exact_frequency.zip)
from A to H:1, with two boardings allowed. Set the period end to
08:09:59. The five-minute headway with `exact_times=1` describes
departures at 08:00 and 08:05. Each ride takes ten minutes.

| Input | Matrix minutes for seeds 1729, 1, 42, 111 and 9141 | Journey arrival |
| --- | --- | --- |
| One exact frequency entry | 17, 18, 15, 17, 19 | 08:10:01 |
| Same two departures as separate scheduled trips | 15, 15, 15, 15, 15 | 08:10:01 |

The [frequency model](../crates/kernel/src/transit/layer.rs) retains
the exact flag. The sampled matrix still draws offsets. Under a
16-minute cutoff, only one of these five draws counts the destination.
Both journey searches use the published departures for every seed.
Repeating a seed makes the draw reproducible. It cannot turn a draw
into a timetable lookup.

### A transfer takes exactly five minutes

Use the [station timetable](../tests/fixtures/station_minimum.zip)
from A to B with two boardings. At H the first bus arrives at 08:10
and the next one leaves at 08:15. Compare the 301-second minimum in
`transfers.txt` with 299 and 300 seconds, then try the [prohibited
transfer](../tests/fixtures/station_closed.zip).

| GTFS rule at H | Matrix minutes | Arrival with `route` and `journey_matrix` |
| --- | --- | --- |
| Minimum of 299 or 300 seconds | 35 | 08:30:01 |
| Minimum of 301 seconds | 35 | 08:40:01 |
| Transfer prohibited | 35 | Unreachable |

The sampled matrix uses physical connections. Only the detailed
searches apply these [GTFS transfer rules](protocol.md#calendars-and-transfer-rules).
At 301 seconds the passenger has to wait for the 08:25 bus.

## Investigating differences with OpenTripPlanner

On 2026-12-27 we compared static schedules on one private metropolitan
network with a projected future calendar. These are synthetic origins,
destinations and query times. The schedule and OSM extract were shared.
OTP 2.10.0 ran locally with its GTFS GraphQL planner. We compared the
earliest returned arrival for depart-at requests and the latest returned
departure for arrive-by requests, after applying the same walking and
journey filters. Use this as a diagnostic case study. The input snapshots
and query coordinates are not distributed.

**1. Compare clocks by trip and stop position.** In an initial sample of
41 rides, all 64 published endpoint clocks matched. Of 18 missing clocks,
16 differed after interpolation. OTP uses whole seconds per intermediate
hop in its [interpolator](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/ValidateAndInterpolateStopTimesForEachTrip.java).
Distance weighting can put the same vehicle at a different stop time.
Viafold exposes both choices. Neither converts an inferred time into a
published one. Use `timetable` and inspect the two event sources.

**2. Hold the boarded trips fixed.** We routed 61 individual walks in OTP
between the same points and stops. OTP took longer on 57, with a median
signed difference of +151 seconds across all 61. Replacing only the
interpolated clocks made 4 of 22 original paths infeasible. Replacing
only the walking times made 20 infeasible, including all 13 paths whose
endpoint gap exceeded five minutes. Substituting both affected 21. This
counterfactual does not establish which replacement path either planner
would choose.

**3. Isolate station access.** In a second OTP graph built from the same
inputs with [subway access](https://docs.opentripplanner.org/en/v2.10.0/BuildConfiguration/#subwayaccesstime)
set to zero, 33 walks fell by exactly 120 seconds, four by 240 and 24
stayed unchanged. Rounded distances were unchanged. The residual median
was +34 seconds. OTP distinguishes [street links](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/StreetTransitStopLink.java)
from [boarding locations](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/BoardingLocationToStopLink.java).
A fixed allowance is an approximation. The experimental OSM reference
match can waive the wrong allowance and stays off by default.

**4. Check pedestrian turns and crossings.** On the zero-allowance
graph, removing intersection delays reduced the median absolute
residual to 17 seconds and changed 29 rounded distances. This changes
path selection as well as time. See OTP's [intersection calculator](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/search/intersection_model/SimpleIntersectionTraversalCalculator.java)
and [signal flags](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/vertex/IntersectionVertex.java). Viafold can
include angular delay and signal time and carry fractional seconds
to the end of each leg. Walks between platforms are verified on the
street network when this option is enabled.

## Matched requests and coverage

The first set contained 12 origin–destination pairs queried in both
directions of time. A second set used 24 additional pairs at other
seconds on the same calendar. OTP returned a selected journey for 24/24
and 41/48 requests. Viafold returned 22/24 and 40/48. Both returned one
for 22 and 39 respectively. The table keeps these denominators fixed
and shows the median absolute endpoint difference in **seconds**.

| Detailed policy | First 22 | Other 39 | Over 5 min, first / other |
| --- | ---: | ---: | ---: |
| Default timing, estimates permitted | 335 | 279 | 13 / 19 |
| Equal-stop interpolation | 334.5 | 244 | 13 / 18 |
| Also change boarding and transfer margins | 333 | 279 | 12 / 19 |
| Also charge 120 s for a metro connection | 55.5 | 116 | 3 / 10 |
| Also route pedestrian turns and signals | 33.5 | 30 | 3 / 5 |
| Also waive allowances for matched OSM references | 35.5 | 41 | 3 / 6 |
| Turns and signals, published events only, no waiver | 278 | 138 | 10 / 17 |

The fifth row used these **optional** fields on the detailed request.
Speeds, boarding counts, duration and walking limits must still match
the reference query. For this panel the walking speed was 3.6 km/h,
walking limit 20 minutes per leg, ride count at most three and total
horizon 120 minutes. See the [request reference](protocol.md#detailed-route)
and OTP [routing defaults](https://docs.opentripplanner.org/en/v2.10.0/RouteRequest/).

```json
{
  "allow_estimates": true,
  "policy": {
    "interpolation": "equal_stops",
    "board_slack_s": 0,
    "transfer_slack_s": 120,
    "subway_access_s": 120,
    "walk_intersections": true
  }
}
```

Across 62 returned journeys with this policy, 127 published and 99
inferred boarding or alighting times matched the reference trip clocks.
With estimates disabled all 218 checked events were published.
For each policy we replayed 31 successful deadlines forward and tested
one second later. The recorded starts met their deadlines and the later
starts did not. This checks local feasibility, not global optimality.
The same route IDs in order appeared in only 12/22 and 30/39 matched
journeys under the fifth policy. Equal endpoints can hide different trips.

### Check a vehicle before changing the walk

The [stop board](protocol.md#check-departures-and-arrivals) can test a
single second by setting `start_s` to that second and `end_s` one
second later. Match the feed, route, trip, stop and event type. Check
`stop_sequence` for repeated calls. Count a headway period separately
from a scheduled departure.

We repeated this lookup in a 181-second window around each recorded
clock and required an exact match within the response. All 236 endpoint
events on OTP's selected rides appeared at the same second with
equal-stop interpolation. Half required estimates. All 226 events on
Viafold's selected rides also matched, including 99 estimates. With
estimates disabled, all 218 events in Viafold's strict journeys were
published and matched. The test verifies the vehicle clock. It does
not verify the walk or the feasibility of the full connection.

### Replay a walk without changing the timetable

Use [stop access](protocol.md#walk-to-or-from-stops) at the origin with
`direction="to_stops"`. Look up the first boarding stop by feed and
local ID. At the destination use `direction="from_stops"` and the last
alighting stop. Compare the returned seconds with the time available
to catch that vehicle or meet the deadline. Account for the boarding
margin separately. A truncated list cannot prove a stop is unreachable.

With the fifth policy, this procedure reproduced all 124 first and
last walks in Viafold's 62 journeys to the second. For the 61 matched
requests, substituting OTP's chosen platforms gave median absolute
walking differences of 20 seconds at the origin and 22 at the
destination. Three access times would miss the first departure and
two egress times would miss the deadline. These counts leave
intermediate walks and vehicle choices unchanged.

### Separate the last street from the last connector

One final walk appeared in two requests. OTP reported 416 seconds
and Viafold reported 935. The street projections were five metres
apart. Even when both walks ended at Viafold's projection, the
durations were 412 and 800 seconds. Three segments of OTP's line
followed an OSM footway tagged
[construction=minor](https://wiki.openstreetmap.org/wiki/Tag:construction%3Dminor).

Rewriting the same PBF without changing tags produced a byte-identical
control graph. Removing only that one construction tag in a test copy
brought Viafold's walk down to 547 seconds. The remaining 131 seconds
were close to the cost of the 135 m straight connector (134,853 ms).
The depart-at gap fell from 439 to 131 seconds. For the arrive-by
request, the revised walk still missed the deadline by 110 seconds. Check
`snap.connector_ms` alongside `snap.gap_m`. An unverified connector
and a path under construction both need local evidence before anyone
can assert a passable route. This experiment supplies neither.

### Explain the eight gaps above five minutes

For each of the 61 matched requests in the fifth row we held each
planner's vehicles fixed and asked OTP to walk each leg separately.
We allowed 120 seconds per transfer in addition to the walk. All 61 OTP
selections and 52 Viafold selections passed this clock check. Four
Viafold journeys missed a boarding, five missed a transfer and two
missed a deadline. The counts overlap. A direct walk between two
stops is a diagnostic approximation to a planner's internal transfer.

| Better endpoint | Requests | What changed when we replayed the legs |
| --- | ---: | --- |
| OTP | 2 | Viafold reached the first platform 74 and 30 seconds too late for OTP's vehicle. |
| OTP | 2 | Both OTP journeys used the footway in the construction test above. |
| Viafold | 1 | OTP's walk and transfer margin exceeded the interval by 12 seconds. |
| Viafold | 1 | The same check missed a transfer by 391 seconds and the final deadline by 149 seconds. |
| Viafold | 1 | OTP's last walk missed the deadline by 15 seconds. |
| Viafold | 1 | The vehicles were feasible in both engines. OTP returned them under a different walking cost. |

In the last case, OTP's initial candidates all failed the client's
limits. The client retried with `walk.reluctance` set to 8. OTP returned
a valid journey on the same three routes as Viafold, arriving 1,103
seconds later. Increasing only that weight to 12 brought the same
three **vehicles** into the response. The arrival gap fell to 23
seconds. Walking speed, time limits, the 30-minute search window
and the 15-result request stayed fixed.

Across all 72 requests, a weight of 12 on **every** search improved
two selected endpoints and worsened 16, with unchanged coverage.
Changing only the seven retries improved one endpoint and left the
rest unchanged. One successful retry does not establish a general
setting. Compare the candidate lists before changing the timetable.

### Explain the five journeys found by just one planner

Four requests succeeded only in OTP. Two points were far from the
street network. The shortest walks to or from a stop took 1,496 and
1,616 seconds in Viafold, including 780 and 748 seconds off the street.
The limit was 1,200 seconds. Moving only the distant point to either
planner's projection recovered the same vehicles for all four trips.
With Viafold's projection the absolute differences were 7, 12, 1 and
63 seconds. Moving the point changes the journey. Keep the connector
in the real request and report the gap to the caller.

The remaining request succeeded only in Viafold. A transfer crossed
two OSM stair segments. The vehicles were 1,282 seconds apart, leaving
1,162 seconds after the transfer margin. Viafold's walk took 1,130
seconds. We varied two [OTP walking parameters](https://docs.opentripplanner.org/en/v2.10.0/RouteRequest/#stairstimefactor)
on copies of the same graph and routed that walk in isolation.

| OTP stair time factor | Stair reluctance | Walk (m) | Walk (s) | Fits the connection |
| ---: | ---: | ---: | ---: | --- |
| 3 | 2 | 1,238 | 1,496 | No |
| 1 | 2 | 976 | 1,183 | No |
| 3 | 1 | 976 | 1,337 | No |
| 1 | 1 | 920 | 1,131 | Yes |

Changing a preference can change the path itself. Even with both
parameters at one, the full OTP search yielded no selected itinerary
under the original limits. The isolated walk explains part of the gap.

Viafold's [stairs setting](stations.md#allow-more-time-for-stairs)
changes elapsed time. With a factor of two or three Viafold chose
another final vehicle and a 411-second transfer. Across the 61 shared
successes with estimates allowed, a factor of three narrowed eight
gaps, widened two and left 51 unchanged. One gap grew from 39 to 356
seconds. With published times only, three narrowed and six widened.
The default stays at one.

## Separate headway assumptions from deadline search

On the [six-feed comparison](reference-checks.md#journeys-on-a-network-with-headways)
66 of the 68 journeys Viafold found relied on unscheduled service.
OTP 2.10.0 [reserves a whole headway](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/transit/model/timetable/FrequencyEntry.java)
on those periods. Viafold's [default](protocol.md#frequency-waits)
uses half. In the first comparison Viafold reported an earlier
arrival or later departure on every shared success. Reserving a
full headway narrowed the median absolute gap from 341 to 69 seconds.

We checked the selected rides directly against the source tables.
For each one, verify service exceptions, the line, the ordered stop
pair, boarding and alighting permissions and the ride duration.
Compare both clocks to published times on scheduled trips. On a
headway service, subtract the boarding stop offset and check that
the inferred start lies in the source period. For Viafold's full
headway also recompute the earliest admissible clock from each
passenger's previous leg and the transfer allowance.

| Search | Published rides | Headway rides | Failed checks |
| --- | ---: | ---: | ---: |
| OTP | 16 | 89 | 0 |
| Viafold, half headway | 19 | 97 | 0 |
| Viafold, full headway | 19 | 94 | 0 |

A valid offset cannot confirm when a vehicle actually ran. The
calendars are projected. These tests check internal feasibility
against their inputs.

### Replay the deadline as a departure

On 31 shared deadlines, every OTP selection finished before the
deadline. The median unused time was 178 seconds. A new forward
request to OTP, **one second later** than its own selected start,
still met the deadline in 28 cases. Adding the entire unused time to
the selected start worked in 25, including 23 with the same ordered
trip templates and boarding and alighting stops. Asking for an hour
instead of 30 minutes and up to 30 candidates yielded no later
feasible starts. Listing unfiltered candidates with a limit of 50
found two.

For example, one itinerary had two rides of 399 and 234 seconds
and waits of 300 and 420 seconds. OTP left 466 seconds unused.
Its own forward replay departed 466 seconds later with the same
rides and met the deadline exactly. The remaining three seconds
between the replayed and Viafold starts came from the three walks.

This test distinguishes the best returned option from a latest feasible
start. It does not establish that Viafold's precise departure will work
under OTP street costs. Only eight of the 31 forward requests at
Viafold's exact selected second met the deadline in OTP. Keep walking
budgets and route choices visible when comparing the two.

### Check the eight one-sided requests

The four OTP-only results used the same endpoint. Its returned street
geometry began or ended within 0.4 m of the projection onto an OSM
service road tagged `access=private`, about 46 m from the point.
Viafold's [street permissions](../crates/kernel/src/street/labels.rs)
exclude that link from ordinary pedestrian routing. The chosen street
was 83 m away and no stop lay within 20 minutes in either direction.
The endpoint match is geometric evidence. It does not establish a
right to use that road.

For all four Viafold-only results the normal OTP response had no
qualifying option after the client's walking check. Raising walk
reluctance to eight recovered two. Keeping the original preferences
and 15 candidates while increasing the search window from 30 to
60 minutes recovered the other two. One still had no result with
50 candidates at 30 minutes. In its forward replay, the first walk
took 39 seconds longer in OTP. Leaving 38 seconds earlier failed.
Leaving 39 seconds earlier met the original deadline. These retries
explain the original misses without changing the coverage counts.

## Check the request horizon

On the [network with station pathways](reference-checks.md#journeys-through-mapped-stations)
one OTP journey took 6,775 seconds after leaving the origin but
started 640 seconds after the request. Its arrival was 7,415 seconds
after the requested departure. The 7,200-second horizon excluded
it. Extending the horizon to 125 minutes also gave Viafold a journey,
taking 7,445 seconds from the request. For deadlines compare the
**requested arrival minus actual departure**. Count unused time
before the deadline as part of the horizon.

The three Viafold-only cases all had deadlines. Asking OTP for a
60-minute search window recovered all three. Hold this setting apart
from the trip limit. The search window affects which candidates the
client sees. It does not determine the maximum duration of a journey.

### Hold the first and last stops fixed

For each of 86 shared journeys, use `stop_access` with the boarding
and alighting stops from OTP. All 172 walks existed under the adjusted
Viafold policy. The median signed differences were +25 seconds at
the start and +18 seconds at the end. In the four cases where OTP beat
Viafold by over five minutes, the Viafold walk alone missed the
required boundary.

| Walk | OTP | Viafold | Available | Miss |
| --- | ---: | ---: | ---: | ---: |
| Exit | 61 s | 66 s | 61 s | 5 s |
| Exit | 120 s | 165 s | 159 s | 6 s |
| Access | 62 s | 112 s | 98 s | 14 s |
| Access | 63 s | 124 s | 68 s | 56 s |

In the opposite direction eight differences exceeded five minutes.
For two, OTP took 12 and 23 seconds too long to reach Viafold's first
vehicle. Two more shared a platform for which the isolated OTP walking
query found no route. The remaining four had a published minimum
transfer time. Compare how the planners apply a passenger margin
before classifying a connection as impossible.

### When does the transfer margin start?

In four of the [station cases](reference-checks.md#journeys-through-mapped-stations)
the walk fit, yet the two planners selected different vehicles.
With the default type 2 constraint in
[OTP 2.10.0](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/transfer/constrained/model/TransferConstraint.java#L213-L243),
the earliest boarding must allow both the regular transfer and the
published minimum plus transfer slack. Use
[`transfer_slack_mode`](protocol.md#calendars-and-transfer-rules)
set to `after_minimum` for this interpretation.

Hold the 120-second passenger margin fixed. The following intervals
are in seconds. Each row identifies the connection that changed the
selected vehicle. The gap columns compare the requested endpoint
with the reference response, in absolute seconds.

| Walk | Published minimum | Available | Required after walk | Required after minimum | Gap before | Gap after |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 102 | 180 | 137 | 222 | 532 | 8 |
| 54 | 119 | 180 | 174 | 239 | 454 | 26 |
| 107 | 178 | 240 | 227 | 298 | 397 | 23 |
| 92 | 144 | 240 | 212 | 264 | 395 | 17 |

The [fixture](../tests/service.rs) sets a minimum equal to the full
interval between two trips. Raising the margin from zero to one
second changes the boarding under `after_minimum`. A forbidden
transfer stays forbidden under either policy. A scheduled departure
exactly at the required second remains valid.

### Compare a pathway clock with a complete journey

Use [the comparison clock](stations.md#choose-how-station-walks-are-timed)
and keep the same 120-second passenger margin. Hold the OTP boarding
and alighting stops fixed in all 86 shared journeys. All 172 endpoint
walks were reachable. The median signed difference fell to +3 seconds
at each end. Matching the [elapsed time on individual edges](reference-checks.md#compare-station-walking-times)
still leaves seven absolute journey differences over five minutes.

| Cases | Observation at the connection |
| ---: | --- |
| 2 | For the reference vehicle, the exit walks took Viafold 66 and 165 seconds. Only 61 and 159 seconds remained. OTP used 61 and 120 seconds. |
| 2 | For the Viafold vehicle, access took 636 and 46 seconds. The isolated OTP walks needed 671 and 285 seconds. Only 659 and 262 seconds remained. |
| 2 | Both used the same 14-second access walk. A separate direct street query in OTP found no walk to that platform. |
| 1 | The gap between vehicles was 780 seconds. Viafold walked 625 seconds. The isolated OTP path took 744 seconds. A zero-margin OTP control found the same vehicles with a 729-second change. |

The last row shows why a standalone walk cannot certify the exact path
a planner used in a transfer. In one of the two exit cases the street
projection alone charged 27.233 seconds. For a passenger, removing
that time would amount to ignoring a physical gap. Inspect the entry
chosen on each graph, the path within the station, the first street
edge and the endpoint gap independently. These cases are diagnostics,
not grounds for changing public access permissions.

### Isolate the entrance and the street

The [exact entrance replay](reference-checks.md#compare-exact-entrances)
used the graph and request horizon above. At one deadline, the rider
was already at the exit coordinate. Removing the trip out to the street
and back brought the walk from 66 to 61 seconds. At the other, a
different directed path led straight to the requested door in 138 seconds
instead of 165 via the street. That fit the 159 seconds available.
OTP used 120 seconds. Both searches now selected the reference vehicles.
The two departure gaps fell from 505 to 35 and from 603 to zero seconds.

To check the remaining cases, load the same OTP 2.10.0 graph. For each
station step, check its ordered pair of stop IDs against the outgoing
`PathwayEdge` records. All 1,258 step observations on C had a match.
This tests direction and connectivity. Parallel paths can share endpoints.
Then follow every `StreetTransitEntranceLink` at each relevant gate and
inspect pedestrian permissions in **both** street directions.

| Residual cases over 300 s | Control |
| --- | --- |
| Three access walks | At the matching door the linked street vertices in OTP had no incoming or outgoing walkable street edge. Its isolated walks to the selected platforms were missing twice and took 285 seconds once. |
| One transfer | The street vertex at the receiving entrance had the same disconnection. The 625-second change in Viafold crosses a street. Exact endpoint handling does not change it. |
| One exit | The requested exit had the same disconnection. OTP needed 179 seconds from the platform. Viafold's direct station walk took 54. An earlier initial walk also fell from 103 to 93 seconds, moving the journey gap from exactly 300 to 310 seconds. |
| One access walk on connected streets | Viafold needed 636 seconds. OTP needed 671 with its default walking preference and 647 with `walk.safetyFactor = 0`. The available 659 seconds admitted the earlier vehicle only on the shorter paths. |

For the last control, change only `preferences.street.walk.safetyFactor`
in [OTP's request](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/routing/api/request/preference/WalkPreferences.java).
The [street traversal](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/StreetEdge.java#L1048-L1064)
uses safety in the weight for selecting a path. Elapsed time still
uses the chosen path's walking distance and speed. With factors 0
and 0.25 the walk was 647 seconds. With 0.5 and 1 it was 671. A full
journey at zero selected the same vehicle and arrival as Viafold.

#### Account for the connected walk

For the 659-second connection, trace the chosen walk in each engine
at 1 m/s. Record the change in elapsed milliseconds at each traversal.
Separate the base street distance from extra time on OSM steps, turns,
connectors, the four station steps and per-edge rounding. No signal
added time on these paths. Round up once for the reported duration.

| Walk | Base street | Extra stairs | Turns | Links | Indoor | Rounding | Total ms | Reported s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Viafold, comparison policy | 531,031 | 0 | 53,000 | 3,766 | 47,584 | 0 | 635,381 | 636 |
| Viafold, `stairs_time_factor = 3` | 531,031 | 13,772 | 53,000 | 3,766 | 47,584 | 0 | 649,153 | 650 |
| OTP, safety 0 | 523,512 | 13,778 | 61,350 | 0 | 47,584 | 8 | 646,232 | 647 |
| OTP, safety 1 | 559,788 | 0 | 63,300 | 0 | 47,584 | 8 | 670,680 | 671 |

The 11-second residual is 10,851 ms before rounding. With safety 0,
OTP adds 13,778 ms on stairs, 8,350 ms more on turns and 8 ms in
[edge timing](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/StreetEdge.java#L825-L900).
It saves 7,519 ms on base distance and 3,766 ms on links. Viafold
charged 35 ms at the origin and 3,731 ms at the gate. OTP's
[entrance link](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/StreetTransitEntranceLink.java)
advanced the clock by zero. The [default OTP stair factor](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/routing/api/request/preference/WalkPreferences.java#L35-L42)
is three. Matching that factor alone leaves Viafold on the same path
and still within the connection. The preferred OTP route at safety 1
avoids those stairs and misses the departure.

A separate diagnostic build changed only OTP's [comparison of states](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/search/strategy/DominanceFunctions.java#L80-L111)
to retain walks entering a junction by different street edges. At
safety 0 it walked 4.451 m farther but saved 7,750 ms on turns and
3 ms on rounding, finishing in 642,930 ms. At safety 1 it still missed
the departure at 667,871 ms. Viafold already [keeps the incoming edge](../crates/kernel/src/street/p2p/timed.rs)
for timed walks. See the [stair and boarding tests](../tests/stair_time.rs).

#### Link the door after island removal

In OTP 2.10.0 the [builder](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/GraphBuilder.java#L147-L158)
links stops and entrances before pruning. The [second pass](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/islandpruning/IslandPruningModule.java#L83-L95)
calls [stop linking](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/StreetLinkerModule.java#L73-L112)
again. That call skips stops with pathways. It does not rerun
[entrance linking](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/StreetLinkerModule.java#L246-L267).

The five large gaps at disconnected doors involved three entrances.
With both island size thresholds at zero, follow outgoing walkable
street edges from their linked vertices. The three components contain
eight, six and four vertices including split points. Match each original
node back to the OSM extract by ID and coordinate. Two components
followed closed railway platform outlines. The other followed an inner
ring of a pedestrian multipolygon. Keeping those small components
does not by itself join them to nearby streets.

[Repeating entrance linking](reference-checks.md#check-the-order-of-entrance-linking)
on isolated doors after pruning brought the three absolute access
gaps from 1,800, 593 and 1,013 seconds to 0, 7 and 7. The transfer gap
fell from 600 seconds to zero and the exit gap from 310 to 10 seconds.

Viafold [filters small components](../crates/kernel/src/street/build.rs)
before [linking entrances](../crates/kernel/src/transit/layer.rs).
The [synthetic test](../tests/stations/streets.rs) places a 39-vertex
island at an exit and a 40-vertex island at the entry. Only the latter
retains pedestrian access. A rider on the main grid cannot reach that
entry. Excluding one flight of stairs takes the entry island below the
threshold and both doors then link to the grid. The test checks both
directions, a rider already at the door, graph reload and the adjacent
seconds at each journey boundary. A projected connector still represents
an unverified gap. Neither graph proves that passengers can cross it.

### Trace ordinary street endpoints

The [address panel](reference-checks.md#compare-ordinary-addresses-near-stations)
had four gaps over five minutes. Two came from a change of vehicle at
the **end** of the journey. For each, rerun both planners one second
before, at and after the first deadline that admits the later vehicle.
Clocks below are seconds since the start of the service day.

| Gap in latest start | Last walk, Viafold / OTP | First qualifying deadline, Viafold / OTP | Gap once both catch the later vehicle |
| ---: | ---: | ---: | ---: |
| 612 s | 457 / 476 s | 67,957 / 67,976 | 12 s |
| 605 s | 658 / 610 s | 53,218 / 53,170 | 5 s |

In the first case, the door Viafold used led to a vertex without
walkable street edges in the OTP graph. In the second, the final
connector cost Viafold 36.1 seconds. OTP's [temporary street link](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/TemporaryFreeEdge.java)
adds selection weight without advancing the clock. That accounts
for part of the 48 seconds. The street paths also differ.

The two departure gaps involved the **same platform change**. The
Viafold walk took 164 seconds. A separate walk in OTP took 233.
The same four indoor steps were available. Compare the street
projections at the door. The nearest point was on a tunnel area
about a metre away. Viafold [excludes tunnels from linking](../crates/kernel/src/street/labels.rs)
and selected steps about 1.2 metres away. The projections were only
2.2 metres apart, but the OTP walk took a detour before rejoining
the path. Changing its safety factor alone did not remove the detour.

- With 300 seconds between vehicles the largest qualifying transfer
  margins were 136 and 67 seconds respectively. Each worked with one
  second less and failed with one more. At 120 seconds only Viafold
  caught the connection. The arrival gap was 339 seconds.
- With 360 seconds both could make the connection. The gap was still
  317 seconds. Inspect OTP with `itineraryFilterDebugProfile = LIST_ALL`.
  Its `similar-legs-filter-85p-1x` notice identified a discarded journey
  within six seconds. Widening the search window alone did not recover it.

The [synthetic test](../tests/stations/entrances.rs) keeps the street
connectors while moving the departure, transfer margin and deadline
across these kinds of boundaries. It checks the integer clocks
independently of either planner's choice of street.

#### Separate the projection from the transfer

On the 164-second change above, the [permanent linker](../crates/kernel/src/street/parkride.rs)
projected the exit onto fixed stairs 1.22 m away. Because the projection
was 2.155 m along the edge, the linker reused the near end. The charged
connector was 2.887 m. The two projections were 2.16 m apart. The actual
street vertices used to start the walks were 3.40 m apart.

Rebuild C from the inputs used for `1504245`. For a sensitivity check
use a **diagnostic copy** of Viafold. First change the threshold for
reusing a permanent vertex from 5,000 mm to 1 mm. Then restore the
original threshold and allow linking to `tunnel=yes` ways. Keep
`covered=yes` and motorway exclusions. Check both changes together.
The unmodified build reproduced the original graph bytes and all 192
journeys or missing results.

| Build | Four indoor steps | Both links | Streets including turns and signal | Total | Reported walk |
| --- | ---: | ---: | ---: | ---: | ---: |
| Viafold | 47,740 ms | 4,445 ms | 111,218 ms | 163,403 ms | 164 s |
| 1 mm | 47,740 ms | 2,772 ms | 113,473 ms | 163,985 ms | 164 s |
| Allow tunnel links, either threshold | 47,740 ms | 2,661 ms | 149,460 ms | 199,861 ms | 200 s |
| Official OTP, standalone walk | 47,740 ms | 0 ms | 184,456 ms | 232,196 ms | 233 s |

For each interval between vehicles, hold the original trips fixed.
Allowing tunnel links reduced the last usable margin from 136 to 100 s
for the 300-second change and from 196 to 160 s for the 360-second
change. In all eight cases the original pair worked at the margin and
one second below. It disappeared one second above. At the requested
120-second margin the first journey switched from two to three
boardings. Its absolute gap fell from 339 to 11 seconds. The second
still had a 317-second gap.

The OTP walk traversed six area edges and a 13.068 m escalator tagged
`conveying=forward`. Its endpoints follow the OSM node order. With no
duration tag, [OTP applies its escalator speed](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/EscalatorEdge.java#L26-L42)
of [0.45 m/s](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/routing/api/request/preference/EscalatorPreferences.java#L17-L25)
and counts 29 whole seconds. In a separate OTP build changing only
that speed to 1 m/s reduced the walk to 217 seconds. Only the escalator
clock changed across the 26 edges. The Viafold tunnel control took fixed
stairs. The original walk used neither flight. These are different paths.

Neither option changed reachability in the 192 requests. Tunnel links
changed five requested clocks at addresses and three at entrances.
The smaller threshold alone changed 45 and nine. It added five seconds
to a final walk and cut one departure gap from 612 to 12 seconds.
Another gap rose from 605 to 608. The measurements do not establish
a level match between any door and a nearby tunnel. Keep both controls
outside the default build. The [synthetic transfer](stations.md#cross-a-street-between-platforms)
checks the same distinction with known topology.

#### Account for all six one-sided journeys

Keep the two-hour horizon and 20-minute walk limit. Change one input
at a time in OTP, starting from the original request each time.

| Control | Effect |
| --- | --- |
| Widen the candidate window from 30 to 45 minutes | Two deadlines now have a match, within 13 and 4 seconds. |
| Set walk safety factor to zero | A 1,365-second approach became 1,165 seconds. Viafold used 1,168. Both directions now have a match, within 7 and 3 seconds. A different shared deadline lost its match under this setting. |
| Hold the alighting platform fixed and walk to the street projection used by Viafold | The other two OTP walks fell from 1,729 and 1,331 seconds to 1,071 and 674. The matching Viafold street walks took 1,068 and 668 seconds before the final connector. |

For the last pair, the street projections were 117 metres apart.
Viafold discarded a ten-vertex component under its [island rule](../crates/kernel/src/street/build.rs)
and charged a 73-second connector to another street. In the compiled
OTP graph, two `AreaEdge` links connect the component to the rest of
the network. Both match consecutive nodes on the outer ring of an
OSM pedestrian multipolygon. The member way alone carries no highway
tag. OTP [builds pedestrian areas](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/osm/internal/walkablearea/WalkableAreaBuilder.java)
and Viafold's street import uses way permissions. Extending the
candidate window to two hours left both journeys unmatched.

These controls explain how a missed connection or a rejected walk
changes coverage. They do not establish which crossing is open to
passengers.

#### Test a pedestrian perimeter

An outer way in that ten-vertex case belongs to a relation tagged
both `highway=pedestrian` and [`abandoned=yes`](https://wiki.openstreetmap.org/wiki/Key:abandoned).
The two tags answer different questions. OTP 2.10.0 checks the
[value of the highway tag](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/osm/model/OsmEntity.java#L851-L870)
against [excluded values](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/osm/model/OsmEntity.java#L44-L59)
including `abandoned`. A separate lifecycle tag did not prevent the
[multipolygon import](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/osm/storage/OsmDatabase.java#L425-L468)
in this case. Viafold takes a conservative approach to ambiguous access.

Repeat the 96 ordinary address requests on two format 8 builds of
the same input. Enabling [pedestrian boundaries](installation.md#walk-around-an-outdoor-pedestrian-area)
left all 96 answers unchanged. The conflicting tag still excluded
this relation. In a separate diagnostic build, ignore only the
`abandoned=yes` test on candidate relations. Keep the node, member,
topology and island checks. The graph gained nine pairs of directed
edges. The small component then had a walking connection to the network.
Both affected requests became unreachable within the original limits.
All 94 other answers were identical. The diagnostic rule stays outside
the product. A closer projection can make a journey longer if it
replaces a straight connector with a detour.

The [fixture](../tests/areas.rs) checks the sequence independently.
Link the small footway before removing islands, then repeat with an
incomplete ring, a barrier and a lifecycle conflict. Control the
projection gap and test both directions at the exact direct-walk
limit and a second to either side. Check permissions again after
reloading the graph.

In the [three-network check](measurements.md#build-with-pedestrian-boundaries)
a closer street also changed which vehicle a passenger could catch.
On A the gap fell from 100.2 to 88.8 metres. Replaying from the old
projection after its 100-second access cost recovered the original
two rides in both graphs. With zero boarding slack, the walk to the
08:53:20 bus took 917 seconds from the original point on the default
graph and 1,036 seconds with perimeter links. The latest starts for
this vehicle were 08:38:03 and 08:36:04. Both worked at the boundary
and one second earlier. One second later both needed a different
vehicle. A passenger starting at 08:37:46 therefore missed the bus
on the second graph. With estimates allowed the alternative arrived
135 seconds later. Requiring published times made the gap 217 seconds.

## Check a one-way station link

A short distance from a stop to the street does not guarantee a walk
in both directions. In a [public rail example](reference-checks.md#trace-the-one-way-approach),
changing one direction tag in a test copy accounts for every transit
difference while leaving all walking controls unchanged. Inspect the
source and the permitted entrance before moving a stop or changing
the walking limit. The [synthetic landing](stations.md#keep-a-connected-entrance-or-exit)
also shows how one second on the final walk can affect a cutoff.

## Check scheduled Rust itineraries

The [pair API](advanced.md#choose-the-rust-itinerary-search) used to
allow a change that the published rules prohibited. The previous
scheduled searches could also drop a later inbound trip that was
allowed to connect. Filtering the final itinerary cannot recover it.
The [small fixtures](../tests/service/itineraries.rs) exercise both
failures, a station minimum, a more specific exception and a fare cap
one cent below the cost.

There is no single transfer model to copy from R5. At
[revision 14baaef](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/transit/GtfsTransferLoader.java#L126)
the loader skips trip and route selectors. The
[range search](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/profile/FastRaptorWorker.java#L897)
can read stop-level rules. The
[alternative search](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/profile/McRaptorSuboptimalPathProfileRouter.java#L487)
uses physical transfers and samples departure seconds.
Viafold keeps the incoming trip identity in passenger searches and
uses a [separate contract for matrix samples](protocol.md#calendars-and-transfer-rules).

### Replay each change

Compare the correction with `cc90061` on 120 pairs on each of the
[three networks](measurements.md#concurrent-requests-across-networks).
Request the fastest trip over two minutes from 07:55, up to 15 minutes
of walking per end, 90 minutes total and two boardings. Repeat with
2.50 per boarding, no discounts and a 5.00 cap. Measure the gap from
alighting to boarding, including the walk. Compare with the minimum
for those stops and vehicles. Exclude through rides from this count.

| Network | Pairs reached, before → after, each policy | Changes below the minimum, each policy | Changes checked after, each policy |
| --- | ---: | ---: | ---: |
| A, ordinary schedules | 95 → 95 | 0 → 0 | 56 |
| B, frequency service | 108 → 108 | 0 → 0 | 78 |
| C, station rules | 98 → 97 | 2 → 0 | 76 |

On C a 120-second gap required 147 seconds. The next vehicle left
540 seconds later. A second gap allowed 420 seconds against a minimum
of 480, with no feasible replacement under the limits. In a separate
diagnostic run, switching off only the rule lookup restored those
two connections under both policies. The other 118 results per policy
were unchanged in that control.

Relative to the older sampler, all 97 shared priced trips on C changed
departure second. Of these, 94 kept their arrival, two arrived later
and one earlier. Without fares, 28 additional trips changed legs or
geometry at the same arrival time. Arrival agreement alone would
miss these differences. All 720 results agreed between one and four
workers. Individual `trip_options` calls also agreed on the 480 pairs
on B and C, including empty lists. Those calls share the passenger
search. The independent evidence for feasibility comes from checking
the transfer gaps and the published clocks in the fixtures.

### Migrate paired itinerary callers

The former Rust entry points were used in the kernel, preparation
and endpoint tests, [service tests](../tests/service/itineraries.rs)
and [itinerary exports](../tests/exports.rs). The public engine,
CLI, HTTP and Python interfaces already used the passenger search.
The inventory covers this repository. For other Rust callers follow
the [parameter mapping](advanced.md#choose-the-rust-itinerary-search).

Before removing the earlier entry points, run both implementations on
five fixture networks before and after reload, six pairs per batch,
one and four workers, fastest and alternative requests, with and without
prices. All 480 pairs matched field for field. On the four-leg example,
the two CSV files matched byte for byte with geometry enabled and with
geometry disabled. An independent CSV reader checked five rows including
the header, with 21 and 20 fields respectively.

Repeat the two-minute workload above against `4722ac2`, now including
alternatives. At each worker count, 1,440 input rows yielded 1,324
itineraries and 240 empty lists. Both searches agreed on counts,
departure and arrival seconds, boardings, estimated wait flags and
fares. Seven rows on A differed. Five reordered tied alternatives.
The other two fastest paths saved 32 and 55 walking seconds at the
same arrival and boarding count. Waiting and in-vehicle time changed.
Compare legs and geometry when they affect the application.

With a separate one-minute margin on A, both searches returned 166
alternatives over 95 reachable pairs. Eight rows reordered ties and
three changed the walking time by +22, −192 and +90 seconds at
unchanged clocks. These comparisons test migration on fixed workloads.
They do not establish equivalence for all networks or tie policies.

## Interpreting a disagreement

- Verify the input hashes, graph version, route mode, date, service
  time zone, feed keys, walk speed and all time limits.
- Inspect `snap` before comparing route times. A distant connection
  deserves inspection even when the planner returns a journey.
- Compare pickup, drop-off, the vehicle, stop position and service day.
  Keep estimated clocks separate. Check every transfer against the
  actual access and egress geometry.
- [Restrict travel to the selected lines](protocol.md#select-transit-routes)
  to test whether a transfer is still feasible. A line restriction
  leaves the choice of vehicle and platform open.
- Check candidate filtering, search windows and the cost objective.
  A generalized cost ranking, an earliest arrival and a Pareto set
  answer different questions.
- Record misses on both sides, signed timing differences and outliers.
  Inspect independent networks before selecting a default. OTP agreement
  is not ground truth or evidence of physically accessible infrastructure.

The experiment compares static trip planning, not live operations. The
[reference matrix tests](../tests/reference.rs) are a separate comparison
against the pinned upstream Rust package. They do not prove equality
with every R5 release or every combination of assumptions.
