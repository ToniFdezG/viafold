# How Viafold computes a trip

Start with the [two-bus example](first-journey.md). The same network
can answer several questions about the trip from Alpha to Bravo.
The calculation you choose determines what a result can prove.

| Question | Calculation | Read the result as |
| --- | --- | --- |
| [Can I catch the bus?](#link-a-point-to-a-street) | `stop_access`, then `route` | Seconds on a walk and a feasible boarding |
| [How late can I leave?](#check-an-arrival-deadline) | `journey_matrix` or `route` | An inclusive arrival deadline and a verified departure |
| [How long will I wait for a vehicle?](#estimate-a-wait-between-vehicles) | `route` | A scheduled boarding or a stated headway assumption |
| [How long does it usually take?](#sample-a-departure-window) | `matrix` | A percentile in whole minutes |
| [What area can I reach?](#map-reachable-areas) | `reach` | A contour of a sampled surface |
| [How many jobs can I reach?](#weight-the-destinations) | `accessibility` | A sum of opportunity weights |
| [Which line will riders take?](frequency-assignment.md) | `assign_frequency` | Expected waiting time and demand per line |
| [How full is the bus?](#follow-passengers-through-the-transfer) | `assign` | Passenger weight on each segment |

## Build one network

The example uses a synthetic [11 by 11 street grid](../scripts/make_grid.py)
and [two scheduled trips](../scripts/make_timetables.py). Run
`./scripts/demo` from the checkout. The builder reads street directions,
mode permissions and turn restrictions. It groups GTFS trips into
patterns that share stop sequences and boarding rules. Street links
connect the two layers.

A saved graph keeps both the timetable and street links. Each
[loaded engine](../ARCHITECTURE.md#one-resident-network) can serve
many requests. Select a service day and an initial time for each
query. A clock like 07:55 is a [service clock](protocol.md#convert-a-service-clock)
in the agency time zone. The example uses a five-minute walking limit
per leg, up to two boardings and an hour for the entire trip.

## Link a point to a street

Move the origin a short distance from Alpha. The new point is
`[-77.0492, 38.90025]`. A [projection](protocol.md#check-projections)
connects it to the street used for walking. The dashed segment estimates
the off-street walk. The arrow follows a street to the stop.

<picture>
  <source media="(max-width: 640px)" srcset="assets/access-narrow.svg">
  <img src="assets/access.svg" alt="A 27.8 metre gap contributes 27 seconds to a 97-second walk. Leaving at 07:57:22 reaches Alpha 61 seconds before the bus">
</picture>

At the default speed of 1 m/s the connector contributes 27 seconds
after rounding down. The full walk to Alpha takes 97 seconds. The
first bus leaves at 08:00 and requires a 61-second boarding margin.
Leave by **07:57:22**. Starting one second later misses the bus.

The street detail is schematic. A wall could block the dashed segment.
Setting `max_snap_m` to 25 rejects this projection. The
[walking response](protocol.md#walk-to-or-from-stops) then reports
`beyond_limit` and retains the measured gap.

## Check an arrival deadline

Return to the original point at Alpha for the rest of the guide.
Even here the walk to the platform takes one second.

<picture>
  <source media="(max-width: 640px)" srcset="assets/transfer-narrow.svg">
  <img src="assets/transfer.svg" alt="R1 leaves Alpha at 08:00 and reaches Transfer at 08:10. After five minutes R2 leaves at 08:15 and reaches Bravo at 08:30.">
</picture>

Read time from left to right on a wide screen and from top to bottom
on a phone. Solid lines show scheduled rides and dashes show time
waiting. The diagram omits the one-second walk at each end.

For a deadline of **08:30:01**, the last walk leaves exactly enough
time to use R2. R1 reaches Transfer at 08:10, five minutes before R2
leaves. Subtract the initial walk and the boarding margin from 08:00.
The latest start is **07:58:58**. An 08:30:00 deadline fails.
[Forward checks around the boundary](accuracy.md#verify-the-last-departure)
verify which second still works.

## Estimate a wait between vehicles

Keep the same grid and compare two [versions of the first line](../scripts/make_network_cases.py).
One runs every five minutes without a fixed timetable. The other
publishes departures at 08:00 and 08:05. Leave Alpha at 08:00:00
and walk one second. Set the boarding margin to zero to isolate
the waiting rule. The ride takes ten minutes and the final walk
takes another second.

<picture>
  <source media="(max-width: 640px)" srcset="assets/frequency-narrow.svg">
  <img src="assets/frequency.svg" alt="At 08:00:01, waits of 150 and 300 seconds give estimated arrivals at 08:12:32 and 08:15:02. The scheduled wait is 299 seconds and arrival is 08:15:01">
</picture>

Dashes show the wait. The open circle marks boarding and the solid
line shows the ride. With an **08:15:01** deadline, the half-headway
estimate fits and the full-headway estimate misses by one second.
Neither predicts when a particular vehicle will leave. In the
scheduled version the traveler misses the first departure and
catches the second, arriving exactly on time.

For the full interval example, build a separate graph from the
[headway feed](../tests/fixtures/headway_dwell.zip) and the
[synthetic grid](../tests/fixtures/grid.osm.pbf), then send this request.

```json
{"op":"route","date":20260715,"at_s":28800,"origin":[-77.05,38.9],"destination":[-77.04,38.905],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2},"policy":{"board_slack_s":0,"frequency_wait":"full_headway"},"allow_estimates":true}
```

Choose the [wait policy](protocol.md#frequency-waits) on each
detailed request. A [sampled matrix](#sample-a-departure-window) uses
its own random draws. Those draws answer a different question about
the distribution of times across a window.

## Sample a departure window

Now ask about starting in the five minutes from 07:55 through 07:59.
The [sampled search](protocol.md#departure-windows) computes one travel
time per minute here. All vehicles have exact timetables. On a network
with frequency service, seeded draws can supply multiple values per
minute. Keep failed samples when ordering the values at each destination.

<picture>
  <source media="(max-width: 640px)" srcset="assets/window-narrow.svg">
  <img src="assets/window.svg" alt="The five departure rows give 15 to 12 minutes to Transfer and 35 to 32 to Bravo, then a miss. P10, P50 and P90 select ranks one, three and five">
</picture>

To Bravo the sorted values are 32, 33, 34, 35 and a missing trip.
For percentile `p` of `n` samples, take rank `ceil(p × n / 100)`,
counting from one. The median is **34 minutes**. The fifth rank is
missing, so p90 is **null**. Sorting each destination independently
means that cells in a percentile row can come from different trips.

To inspect a particular boarding, return to its departure time
and run a [detailed search](protocol.md#detailed-route). For an
analysis of every minute and draw, use
[expanded matrices in Rust](advanced.md#inspect-individual-samples).

## Map reachable areas

Fix the departure at 07:55. A [surface](protocol.md#reach) records
the travel time to each sampled cell. Trace the boundary of cells
below each cutoff. The diagrams show the GeoJSON rings at zoom 12
on the same street grid, with north up. All three use a five-minute
walking limit per leg.

<picture>
  <source media="(max-width: 640px)" srcset="assets/reach-narrow.svg">
  <img src="assets/reach.svg" alt="Separate reachable areas appear around Alpha, Transfer and Bravo as the budget grows from 5 to 20 to 40 minutes">
</picture>

At five minutes only the origin area is reachable. Twenty minutes
allows a ride to X and a short walk. Forty allows a transfer and
a second ride to B. The gaps between the shaded areas are expected.
A rider can pass through a neighbourhood without being able to get
off there.

The synthetic map ends at the outer streets. Contours can stop short
of a boundary point, as at B. Use a separate point calculation to
count jobs or verify an address. The totals above come from the two
destinations directly.

## Weight the destinations

Suppose there are three jobs at X and five at B. For each destination,
multiply its jobs by a weight between zero and one based on the travel
time. Add the contributions. With a 30-minute step cutoff, X contributes
three jobs and B contributes zero. The test is strictly below the
cutoff, using the analysis time in seconds before rounding.

<picture>
  <source media="(max-width: 640px)" srcset="assets/decay-narrow.svg">
  <img src="assets/decay.svg" alt="Five decay functions. Circles show the weight at Transfer and squares show the weight at Bravo">
</picture>

Each vertical scale runs from zero to one. The circle marks X at
15 minutes and the square marks B at 35. These are the analysis
times in this fixture. A detailed search separately accounts for the
final second to the door.

| Weight | Meaning in this example |
| --- | --- |
| Step | A job contributes one before 30 minutes and zero from 30 minutes onward. |
| Linear | The weight falls across a 20-minute interval centred on 30 minutes. |
| Logistic | A smooth transition around 30 minutes, with a standard deviation of 10 minutes. |
| Exponential | The weight halves every 30 minutes within the displayed range. |
| Fixed exponential | A rate of 0.001 per second sets the decay independently of a cutoff. |

The [protocol](protocol.md#accessibility) gives the supported ranges.
The [closure example](first-journey.md#measure-the-effect-of-a-closure)
uses the step rule. Closing R2 reduces the jobs accessible within
36 minutes from eight to three.

## Follow passengers through the transfer

Use the same trips with synthetic demand weights. The widths show
passengers on each segment. At X, 1.25 passengers finish and four
start. The 13 continuing riders board a second time.

<picture>
  <source media="(max-width: 640px)" srcset="assets/assignment-narrow.svg">
  <img src="assets/assignment.svg" alt="Of 14.25 riders on R1, 1.25 finish at X. Thirteen change to R2 and four join them, so 17 reach Bravo.">
</picture>

There are **18.25 passengers and 31.25 boardings**. A vehicle capacity
of 16 on R2 leaves one passenger above capacity. The
[occupancy report](assignment.md#check-vehicle-occupancy) measures
an overload. It does not choose who waits or how they reroute.

## Reproduce the diagrams

Run from the root of the checkout with the [development tools](../CONTRIBUTING.md#verification).

```sh
cargo build --locked
uv run --no-project --python 3.13 python -IB scripts/render_examples.py target/debug/viafold
cargo run --locked --example assignment
cargo run --locked --example service
uv run --no-project --python 3.13 python -IB scripts/check_docs.py
uv run --no-project --python 3.13 python -B -m unittest discover -s scripts -p 'test_diagrams.py'
```

The [renderer](../scripts/render_examples.py) builds a fresh example
in a temporary directory. It checks the [graph inputs](first-journey.md#build-one-graph)
against the linked stops, directed edges and two transit legs. A
separate test places each stop from its GTFS coordinates. The renderer
also compares the street access, reach, departure, frequency and decay
diagrams with CLI results. It checks the
nearest ranks and the five weighting formulas independently.
Contour traversal can start at different vertices across platforms.
For drawing, it rotates each closed ring to a consistent start and
sorts the components and holes. The winding, vertices and association
of holes with shells stay intact. The original GeoJSON is unchanged.

All figures have a narrow layout and an embedded dark palette.
The renderer checks both versions. Use `--write` to refresh the
calculated figures and the palette in each SVG after reviewing
the underlying values.

The [execution trace](../ARCHITECTURE.md) uses the first three of
the five departure minutes. The renderer compares the two tables
with leg arrivals and checks all three results. The [street index](../ARCHITECTURE.md#street-directions)
test derives the outgoing and incoming rows from four segments.

The [timetable check](../scripts/check_docs.py) compares the transfer
dots in both layouts with GTFS stop times. [Diagram tests](../scripts/test_diagrams.py)
check the [fleet chart](service.md#follow-six-departures) against
the trips and the [station paths](stations.md#reproduce-a-transfer)
against traversal times. The passenger bands use the weights in the
[Rust assignment example](../examples/assignment.rs).
