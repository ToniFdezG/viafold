# Moving a routing workload to Viafold

Start with the unmodified OSM extract and GTFS archives. [Build a new
graph](installation.md#your-first-network) with the intended access
profile. Viafold has its own graph format and query schema. Keep a
working copy of the previous router until the checks below pass.

## Choose a query

| Existing task | Viafold operation | Comparison unit |
| --- | --- | --- |
| r5r travel-time matrix | [`matrix`](protocol.md#matrix) | One cell for each sample, origin, destination and percentile |
| R5 opportunity analysis | [`accessibility`](protocol.md#accessibility) | One weight column per opportunity type, one score per cutoff |
| OTP depart-at or arrive-by journey | [`route`](protocol.md#detailed-route) | Boardings, events and door-to-door seconds |
| Rust paired itineraries | [`kernel::trip_options`](advanced.md#choose-the-rust-itinerary-search) | Pair order, sampling, route groups, fare and detailed legs |
| Several itineraries for a traveler | [`plan`](protocol.md#compare-alternatives) | Arrival, walking and transfers at the selected departure |
| Many origins with a fixed arrival deadline | [`journey_matrix`](protocol.md#journey-matrix) with `arrive_by` | Latest feasible departure and arrival in seconds |
| Travel-time surface or isochrone | [`reach`](protocol.md#reach) | Sampled points before polygon boundaries |
| Nearby stops and route lists | [`stops` and `routes`](catalogue.md) | Scoped identities, distance order, service date and retained trips |
| Station departures or dated trip details | [`stop_board`](protocol.md#check-departures-and-arrivals) and [`timetable`](protocol.md#inspect-a-graph-or-a-trip) | Feed, service date, trip and stop sequence |
| Passenger loading | [`assign`](assignment.md) | Weighted demand, boardings, time in vehicles and travel distance |
| Changed service, street costs or fares | [Route filters](protocol.md#select-transit-routes) or [Rust scenarios](advanced.md#test-a-service-change) | Difference from an unchanged baseline |

Use [Python](python.md) for a notebook, [stream](protocol.md) for a
long-lived subprocess and [HTTP](http.md) for several trusted local
clients. An R script can run the CLI and read a [Parquet table](export.md).
An OTP client needs to translate its GraphQL requests and response fields.

## Preserve the meaning of the request

### From R5 and r5r

Keep a separate table of IDs in the exact input order. Viafold returns
zero-based indices and preserves repeated departures. Normalize sparse
results to the same set of origin and destination IDs before comparing
cells. Count missing pairs separately and preserve zero-minute trips.

Record the departure window, draws per minute, percentiles, maximum
walk and ride count. R5's [matrix coordinator](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/analyst/TravelTimeComputer.java)
combines several searches. Its [transit worker](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/profile/FastRaptorWorker.java)
reuses scheduled work across departure minutes and draws offsets for
headway service. Match the clock and sampling assumptions before
interpreting a percentile. Test a timetable-only case first. Identical
seeds alone cannot establish that two engines draw the same vehicles.

Viafold can reuse access and egress within [one batch](advanced.md#reuse-a-transit-query-across-departure-times).
Use one request for several departure times with the same points and
policy. For a strict arrival constraint use a journey matrix. A rounded
time or sampled percentile cannot certify a connection.

### From a native travel-time matrix

The [Viafold native comparison](measurements.md#compare-native-routers)
checks reachability and every result in the agreed workload. At the
low-level Rust boundary point tuples use latitude first. Viafold's
public coordinates, JSON and Python take **longitude first**.

Separate supported query options from experiments that require the
[embedded Rust kernel](advanced.md). Inspect fare and service rules
in your own inputs. An equal time matrix says nothing about whether
two fare frontiers or sets of alternatives agree.

### From OpenTripPlanner

Convert the timestamp using [`clock`](protocol.md#convert-a-service-clock)
on the correct agency date. OTP's [service-day helper](https://github.com/opentripplanner/OpenTripPlanner/blob/521cd5d8acaae628878f43bf5946f4942c118548/utils/src/main/java/org/opentripplanner/utils/time/ServiceDateUtils.java)
and Viafold both anchor GTFS seconds at local noon minus twelve elapsed
hours. A repeated local time needs an explicit offset. Record the
source service date of each leg across midnight.

Agree on which itinerary to compare. For a fixed departure, compare
earliest arrivals after the same filters. For a deadline, compare latest
departures. OTP can return itineraries from a wider search window.
Viafold's `plan` compares tradeoffs at one departure. For an arrival
request this is the latest feasible departure. Report differences in
coverage separately from the time error on shared journeys.

If the vehicles differ, compare stop access, pickup rules, boarding
margins and transfer paths. OTP's [street traversal](https://github.com/opentripplanner/OpenTripPlanner/blob/521cd5d8acaae628878f43bf5946f4942c118548/street/src/main/java/org/opentripplanner/street/model/edge/StreetEdge.java)
can charge elapsed time and preference costs separately. A [stair
factor](stations.md#allow-more-time-for-stairs) adjusts time. It cannot
reproduce every preference used to rank paths. See the [walk and
transfer study](accuracy.md#investigating-differences-with-opentripplanner)
before changing the policy.

### From a many-to-one arrival search

When migrating a shared deadline, keep the destination fixed and
compare each origin's latest feasible departure. Viafold's [detailed
clock search](../crates/kernel/src/itinerary/options/clocks.rs) shares
preparation across the clocks for a pair. Measure the actual number
of origins, destinations and clocks you intend to run.

Check time and distance on station walkways in each direction.
Viafold exposes [directional steps](stations.md#inspect-directional-evidence)
and boarding evidence. A permitted path to a platform does not
guarantee that the return walk uses the same stairs or gate.

## Compare routing workloads

Choose the task first. [The r5r maintainers' discussion](https://github.com/ipea/r5r/issues/108#issuecomment-785396844)
explains why changing the number of destinations changes the apparent
advantage of a matrix search over repeated point-to-point calls.
[OTP 2 focuses on passenger information](https://docs.opentripplanner.org/en/latest/Analysis/).
Keep matrix throughput and journey latency in separate reports.

- **Matrices.** Publish the origin and destination counts. Match the
  [r5r settings](https://ipea.github.io/r5r/reference/travel_time_matrix.html)
  for threads, time window, percentiles, draws and seed. Compare every
  result, including zero and missing trips. Repeat frequency cases with
  different seeds and report the spread.
- **Journeys.** Use the same departure or arrival constraint. Compare
  fixed times first, then test equal windows separately. Record the
  actual [OTP search window](https://docs.opentripplanner.org/en/v2.10.0/RouteRequest/#rd_searchWindow),
  retries, alternative limits and walking rules. Report successes on
  both sides, successes on only one side and timing differences on
  shared trips. If the searches differ, show costs without claiming an
  equivalent-work speedup.
- **Timing.** Separate graph build, startup, first query and repeated
  queries. Record [JVM warm-up](https://docs.opentripplanner.org/en/v2.10.0/RouterConfiguration/#warmup),
  caches, client overhead and the point where timing stops. Alternate
  execution order across fresh processes to [limit drift](https://google.github.io/benchmark/user_guide.html#--benchmark_enable_random_interleaving-benchmark_enable_random_interleaving).
  Publish per-run results, median and p95 latency, CPU seconds and peak
  resident memory alongside coverage.

The [historical comparisons](reference-checks.md) use private networks.
For independent replication use redistributable inputs, pin their
checksums and versions, and share the request generator, settings and
scoring code. Follow the [measurement procedure](measurements.md#before-replacing-a-reference-engine)
before making a deployment decision.

## Decide whether to switch

1. Freeze input revisions, scenario changes, time zone and realtime
   snapshot. Include missed trips, repeated stops, a night service and
   an exact transfer boundary. Keep passenger coordinates private.
2. Run the [small worked case](first-journey.md). On your own network,
   test one second before, at and after each important deadline. Replay
   a latest departure forward and verify the actual arrival.
3. For each engine count unavailable, estimated, rejected and failed
   results separately. For common journeys compare matching stop events
   before comparing walking time or geometry.
4. [Measure construction, loading and warm requests](measurements.md)
   separately. Record peak resident memory, CPU time, wall time and
   saved bytes. Check one and several clients on the same host.
5. Keep the old graph available during the rollout. Change the reader
   only after checking [migration notes](../RELEASES.md), representative
   answers and resource budgets for the target deployment.

[All guides](README.md) · [Source revisions and licenses](../THIRD_PARTY.md)
