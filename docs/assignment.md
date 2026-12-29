# Passenger assignment

Use measured or modeled demand to find how many riders use each part
of a service. A demand record identifies two points, a clock and a
weight. With timetable assignment Viafold puts its entire weight on the fastest feasible journey.
A record can also produce a direct walk, a miss or a rejected estimate.
The model is deterministic. You can [compare loads to available places](#check-vehicle-occupancy) after the search.

For a split among competing lines, see [frequency assignment](frequency-assignment.md).

## Follow passengers through a transfer

Run the [Rust example](../examples/assignment.rs) from the checkout.
It uses the same [two services](accuracy.md#check-a-scheduled-trip)
as the tutorial and checks the [seven demand records](../examples/assignment.json).

```sh
cargo run --locked --example assignment
```

<picture>
  <source media="(max-width: 640px)" srcset="assets/assignment-narrow.svg">
  <img src="assets/assignment.svg" alt="Of 14.25 riders on R1, 1.25 finish at X. Thirteen change to R2 and four join them, so 17 reach Bravo.">
</picture>

Band thickness is proportional to passenger weight. R1 leaves A
with 14.25 riders. At X, 1.25 end their journeys and
13 change to R2. Four more board R2 at X. R2 carries 17 riders to B.
The fractional values can represent expansion weights from a survey.
For this example the totals must satisfy both checks.

| Check | Calculation | Result |
| --- | --- | ---: |
| Account for the original demand | 18.25 on transit + 3 direct + 9 unreachable + 0 rejected estimates | 30.25 |
| Account for boardings | 18.25 on transit + 13 transfers | 31.25 |

Seven riders have a destination off the network. Another two start
at 08:00, too late to board the first bus. The example uses a three-minute
walking limit. The totals depend on these choices.

## Describe the demand

Pass a [journey matrix query](protocol.md#journey-matrix) in `query`,
without an inner `op`. Use transit mode. The service clock, allowed
lines, accessibility, transfer rules, direct walks and evidence policy
are the same as a detailed route. All records must use the same
departure or arrival interpretation.

| Demand field | Meaning |
| --- | --- |
| `origin` | Zero-based index in `query.origins` |
| `destination` | Zero-based index in `query.destinations` |
| `sample` | Zero-based index in `query.at_s`, default 0 |
| `passengers` | Positive finite weight, including fractional demand |

Every record adds demand. Repeating a record adds its weight again.
To represent 40 riders spread evenly over four sample times, give
each sample weight 10. For independent scenarios, use separate calls.
Inputs with no passengers can be omitted. Keep addresses, observed
traces and small private groups out of shared results.

## Read the rows

Call `Engine::assign` in Rust, [`Network.assign`](python.md#count-riders-on-each-segment)
in Python or send the [stream request](protocol.md#passenger-assignment)
over the CLI or HTTP. The order below lets a consumer use bounded
memory. Check `kind` on each row.

1. With `by_pair`, `pair` rows follow demand order. The `index` joins
   the input. `journey` is a [clock result](protocol.md#journey-matrix).
   Per-traveler `riding_s` includes on-board dwell between linked trips.
   `waiting_s` includes initial and transfer waiting. Walking, riding
   and waiting sum to the trip's duration. Unsuccessful pairs have
   null durations.
2. Each occupied `segment` starts at `position` in `pattern` and
   ends one position later. `from` and `to` are platform IDs within
   `feed`. The same two stops can appear several times. `distance_m`
   follows the [shape cuts](../ARCHITECTURE.md#shape-distances).
   Trips with the same pattern and direction are pooled. A pattern
   index is local to the selected timetable snapshot.
3. With `by_trip`, the optional `trip` breakdown follows each group
   of segment rows. The trip ID, schedule index, original stop sequences
   and first departure distinguish runs. `start_s` and `departure_s` use
   the **source service date** even on an overnight query. For a service
   with only a headway, `expected` is true. Loads are pooled on the
   template and both clocks are null. Never add the breakdown to the
   segment total.
4. A `stop` row counts real boardings and alightings. Transfers enter
   at the boarding platform. A [stay-seated change](protocol.md#staying-on-board)
   creates neither an alighting nor another boarding. Its passengers
   contribute to the next line's `continuations`.
5. The `route` rows group by feed, line and direction over the request.
   `peak` is the busiest single pattern segment pooled across runs,
   with ties resolved by pattern and then position. `passenger_hours`
   charges dwell between linked trips to the following line.
   `passenger_km` is null if any occupied segment lacks a distance.
6. The final `summary` partitions `requested` into `transit`, `direct`,
   `unreachable` and `estimates_required`. The `estimated` count overlaps
   successful trips. A rejected estimate supplies no load.

For streamed requests verify `end.rows` too. On any failure or cancellation
discard the entire output, including any earlier pair rows.

## Check vehicle occupancy

Add `capacity` to an assignment to identify crowded parts of the
timetable. Supply places per vehicle, using the same passenger units
as the demand. A standing-room policy can use a different limit from
a seated-only study. Keep the definition consistent across the study.
The comparison leaves every journey and passenger weight in place.
It cannot predict who will be denied boarding or which alternative
they might take.

For the [seven records](../examples/assignment.json) above, suppose the
default is 16 places and T1 has 15. The [Rust example](../examples/assignment.rs)
runs both calculations. Its feed is named `line`. Substitute the feed
name from `info` if you built the [tutorial](first-journey.md) graph.

```json
{
  "capacity": {
    "default": 16,
    "rules": [
      {"kind": "trip", "feed": "line", "trip": "T1", "capacity": 15}
    ]
  }
}
```

| Occupied run segment | Load | Places | Load factor | Excess |
| --- | ---: | ---: | ---: | ---: |
| T1 from A to X | 14.25 | 15 | 0.95 | 0 |
| T2 from X to B | 17 | 16 | 1.0625 | 1 |

With `by_trip` enabled, each `trip` row includes `occupancy`. The
`load_factor` is `load / capacity`. The `excess` is demand above
capacity, with a minimum of zero. Exactly full vehicles have zero
excess. The sum of excesses across segments can count the same rider
more than once.

With or without `by_trip`, each `route` and the final `summary`
include `crowding`. The counts refer to **occupied run segments**.
A vehicle carrying the same riders past four stops contributes three
segments. The following three groups partition the occupied breakdown.

| Field | Includes |
| --- | --- |
| `assessed` | Identified departures with a capacity. `over_capacity` counts the subset with positive excess. |
| `missing_capacity` | Identified departures without a matching rule or default. All three occupancy values are null. |
| `pooled` | Headway templates without individual departure times. A nominal capacity can be shown, but factor and excess are null. |

`peak_load_factor` covers only assessed segments and is null when
there are none. Check the missing and pooled counts before comparing
two lines. For example, 3 and 8 riders on two exact departures with
8 places each give a maximum factor of 1. A pooled load of 11 riders
on an expected headway gives no single-vehicle factor.

### Choose capacity rules

Order in the input has no effect. The first matching level below wins.

| Priority | `kind` | Fields in addition to `capacity` |
| ---: | --- | --- |
| 1 | `trip` | `feed`, `trip`. Applies to every occurrence on every included service date. |
| 2 | `route` | `feed`, `route`, `direction` equal to 0 or 1. A missing direction cannot match. |
| 3 | `route` | `feed`, `route` with direction omitted. Includes unknown directions. |
| 4 | `mode` | `mode` from the [transit modes](protocol.md), for example `BUS`. Covers all feeds. |
| 5 | Default | Set `default` directly in `capacity`. Omit it to keep unmatched capacities unknown. |

Use positive finite numbers, including at least one rule or a default.
Up to 4,096 rules are allowed. A repeated key, invalid mode or direction,
or unknown scoped route or trip fails the request. Keys are checked
against the loaded graph, even if a service is inactive on the query
date. Valid modes and directions can match no departures. A vehicle
that continues under another trip ID uses the rule of the new trip.
Set consistent capacities for linked trips when modeling a single
unchanged vehicle. No comparisons appear when `capacity` is omitted.

See the [independent checks](measurements.md#verify-vehicle-occupancy)
and [Python example](python.md#count-riders-on-each-segment).

## Work and limits

A request accepts up to 4,096 positions per axis, 64 clocks and 65,536
demand records. Here `cell_budget` counts input records per batch,
from 1 through 65,536. The engine can use smaller batches of up to
4,096 records. It avoids building the Cartesian matrix. Identical
keys share a search within a batch. Weight addition follows input order.
For many destinations from one origin, place the records for that
departure in the same batch when possible. Eligible groups can
[share a timetable scan](measurements.md#compare-shared-departures).

The engine refuses over one million selected rides, 262,144 distinct
occupied intervals or one million output rows. A capacity study tracks
run intervals even when `by_trip` is false. Optional breakdowns
count toward those limits. The [wire limit](protocol.md) also applies.
Splitting a request changes the meaning of its peaks. Recombine loads
by full keys before finding a maximum. Retain the same graph snapshot
and time coverage across the batches.

Use the [tests](../tests/assignment.rs) for more cases, including
overlapping calendars, identical IDs in different feeds and the
difference between a headway template and exact frequency departures.
See [how the totals are computed](../ARCHITECTURE.md#passenger-assignment)
and [what changed in the comparison](measurements.md#compare-passenger-assignment).
