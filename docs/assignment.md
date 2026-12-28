# Passenger assignment

Use measured or modeled demand to find how many riders use each part
of a service. A demand record identifies two points, a clock and a
weight. Viafold puts its entire weight on the fastest feasible journey.
A record can also produce a direct walk, a miss or a rejected estimate.
The model is deterministic. It assumes vehicles have room.

## Follow passengers through a transfer

Run the [Rust example](../examples/assignment.rs) from the checkout.
It uses the same [two services](accuracy.md#check-a-scheduled-trip)
as the tutorial and checks the [seven demand records](../examples/assignment.json).

```sh
cargo run --locked --example assignment
```

![Passenger counts before and after the transfer at X](assets/assignment.svg)

R1 leaves A with 14.25 riders. At X, 1.25 end their journeys and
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
occupied intervals or one million output rows. Optional breakdowns
count toward those limits. The [wire limit](protocol.md) also applies.
Splitting a request changes the meaning of its peaks. Recombine loads
by full keys before finding a maximum. Retain the same graph snapshot
and time coverage across the batches.

Use the [tests](../tests/assignment.rs) for more cases, including
overlapping calendars, identical IDs in different feeds and the
difference between a headway template and exact frequency departures.
See [how the totals are computed](../ARCHITECTURE.md#passenger-assignment)
and [what changed in the comparison](measurements.md#compare-passenger-assignment).
