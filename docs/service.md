# How many vehicles does the timetable need?

A line can offer frequent departures with few vehicles if the trips
are short. When a vehicle changes lines, adding the two line totals
counts it twice. Viafold answers three separate questions on the
same [service clock](protocol.md#convert-a-service-clock).

| Question | Measure | Unit |
| --- | --- | --- |
| How frequent is the service? | Mean and longest gap between consecutive departures | Seconds |
| How many vehicles are running at once? | Peak number of trips in progress | Vehicles |
| How many vehicles cover the day? | Distinct assignments under a stated turnaround policy | Vehicles |

Use [Python](python.md#compare-service-and-vehicle-needs), send
[`supply` and `fleet` requests](protocol.md#service-and-fleet) through
the command line or HTTP, or call [the Rust engine](../src/service.rs).

## Follow six departures

Run the [Rust example](../examples/service.rs) from the checkout.

```sh
cargo run --locked --example service
```

The [synthetic feed](../scripts/make_timetables.py) contains two lines.
Trips T1 and T2 share a block across lines. Trip T3 has the same block
ID, but starts five minutes before T1 finishes. A second vehicle must
cover that overlap. The remaining trips have no block.

The diagram uses a 60-second minimum turn and a 35-metre terminal
radius. Follow one row to see which trips a vehicle covers. Read down
at any time to count the vehicles in service.

<picture>
  <source media="(max-width: 640px)" srcset="assets/fleet-narrow.svg">
  <img src="assets/fleet.svg" alt="Vehicle 1 covers T1 and T2, vehicle 2 covers T3, and vehicle 3 covers T4 to T6. At most two vehicles run at once.">
</picture>

Each bar spans one trip. T2 is the only trip on R2. The lower line
counts active trips, excluding the idle gaps on each vehicle's row.
The first two vehicles overlap at 08:05, the first second of the peak.
Vehicle 3 finishes T4 at Alpha at 08:32. Its next trip departs at 08:33
from another stop about 33 metres away.

| Minimum inferred turn | Terminal radius | Vehicles assigned | Peak | Idle seconds |
| ---: | ---: | ---: | ---: | ---: |
| 60 s | 0 m | 4 | 2 | 360 |
| 60 s | 35 m | 3 | 2 | 420 |
| 61 s | 35 m | 5 | 2 | 300 |

Each case has **4,320 seconds** of running time and one block conflict.
The middle case allows T4, T5 and T6 to use the same vehicle. It assumes
the vehicle can move between those two stops inside the one-minute turn.
A radius alone cannot establish that the street layout permits the move.

## Measure service by band

[`transit_supply`](../crates/kernel/src/supply/bands.rs) selects trips by
first departure on the requested date. A trip at 08:00 belongs to
[08:00, 09:00). Include extended times such as 25:00 on the originating
service date. With no bands, the report covers all selected departures
and extends the nominal 24-hour frame to whole hours as needed.

Each nonempty group has a feed, line, optional direction or pattern
and zero-based band index. Bands may arrive out of order and must be
disjoint. The result uses graph order, then direction and input band.
A missing direction stays separate from directions 0 and 1.

- The mean gap is the last departure minus the first, divided by
  `trips - 1`. The longest gap includes ties. A single departure has no gap.
- Running time spans first departure through final arrival. Percentiles
  use the empirical distribution with averaging at jumps (type 2).
  Duration and distance totals include every occurrence.
- A distance follows the same shape cuts as the itinerary. Without a
  shape it joins consecutive linked street vertices. A group missing
  any required distance has null distance, speed and vehicle-km.
  Speed divides mean distance by median duration and requires positive time.
- For a directional group, add the two median running times in the same
  band and two terminal layovers (600 seconds each by default). Divide
  by a positive mean headway and round up for a rough fleet estimate.
  A missing opposite direction or a pattern report repeats the outward
  median and sets `assumed_return`. A combined line omits this estimate.

For example, R1 direction 0 has departures at 08:00, 08:05 and 08:33.
The mean gap is 990 seconds and the longest is 1,680. Its running times
are 600, 720 and 420 seconds. The opposite median is 840 seconds, so the
cycle is 2,640 seconds. The three-vehicle estimate ignores block conflicts
and time-of-day peaks. Use the actual run assignment to examine those.

## Interpret vehicle assignments

[`transit_vehicles`](../crates/kernel/src/supply/fleet.rs) streams runs
in departure order and returns summaries by route with a network total
last. Vehicle numbers start at one and apply only to this request.
A grid samples simultaneous runs at `start_s + i × step_s` up to the
exclusive end. Full-day peaks use every event, including events between
samples. A vehicle is busy from departure inclusive to arrival exclusive.

1. For a scheduled trip with a [GTFS block](https://gtfs.org/documentation/schedule/reference/#tripstxt),
   use the first available vehicle in the same feed and block. Count a
   conflict for each extra vehicle needed when all are still busy.
   A block may change lines. Riders need a separate [through service](protocol.md#staying-on-board).
2. Reserve an explicit same-day through link when both scheduled trips
   lack blocks, the link is unambiguous in the selected service, the first
   departure precedes the second and the arrival still makes the connection.
   Branches and mandatory reboarding do not reserve a vehicle.
3. Otherwise reuse the earliest available vehicle on the same line at
   the departure terminal, breaking ties by vehicle number. The inferred
   layover defaults to zero. A positive radius groups terminals connected
   by a chain of qualifying straight-line distances on that line.
4. For simultaneous departures, process zero-duration trips first, then
   use graph order. The `zero_duration` count makes those assumptions
   visible. A one-call trip has no movement. `excluded_single_calls`
   counts its active template once before any time-band selection.

The network counts vehicles once across lines. Idle seconds belong to
the line of the next trip. A route filter reassigns the selected service.
Depot travel, deadheading, shifts, charging, operating costs and a global
minimum fleet are outside this model.

## Check uncertainty and limits

Both reports use the timetable in the loaded graph, including applied
updates. Frequency periods generate departures from the start in steps
strictly before the end. `headway_only` counts occurrences with no exact
departure. `estimated` also covers a qualified first departure or last
arrival. A frequency template never asserts a shared physical vehicle.
These values describe planned service. They cannot establish actual
vehicle positions or on-time performance.

On a valid inactive date, supply has no groups and the fleet has an
empty network summary. A graph without transit fails explicitly.
The maximum is five million selected departures, 131,072 supply groups
and one million requested grid values across all summaries. Fleet
reports check for cancellation while matching [through services](protocol.md#staying-on-board)
and counting the successors of each vehicle. A cancelled call or a
failed sink invalidates all preceding rows.

[Regression tests](../tests/supply.rs) check the example, cancellations,
simultaneous work, delayed connections, feed scope, graph reload and
scenario isolation. The [expanded oracle](../crates/kernel/src/supply/bands/tests.rs)
checks the compressed calculation against every departure on small inputs.
