# Can I arrive by 08:30?

Two buses connect Alpha to Bravo. You need to be at the destination
by 08:30. A travel-time matrix shows a 35-minute trip from 07:55.
Is that enough time?

With the Python package installed, [run the bundled example](python.md#try-a-matrix-offline)
in an empty directory. It uses the same synthetic street grid and
scheduled services as this guide. For the command-line steps below,
run from the repository root in one shell. Both workflows run offline
after installation.

The [illustrated guide](computations.md) follows the street walk,
transfer, percentile ranks, contours and passenger loads for this network.

## Choose a Python method

| Question | Method and time arguments | Result |
| --- | --- | --- |
| What is the median across 30 departure minutes? | `matrix(departures_s=[27600], sampling={"window_minutes": 30, "percentiles": [50]})` | Minutes by destination |
| When will I arrive and how often do I board? | `journey_matrix(at_s=[28500])` | Status, arrival seconds and boardings per cell |
| How long does each trip take? | `journey_durations(at_s=[28500])` | Elapsed seconds and estimate indices |
| Which vehicles and walks are involved? | `route(at_s=28500)` | One itinerary or `None` |

The three fixed-time calls apply GTFS transfer minima and prohibitions.
Use `arrive_by=True` to treat `at_s` as a deadline. The sampled
matrix uses physical connections, so it can count a prohibited change.
[Run the four calls offline](../skills/viafold/references/analysis.md)
using the example network. The two matrix axes are lists. A single
route takes one origin and destination. The [30-minute windows](protocol.md#departure-windows)
start at 07:40 and 07:55. At 07:55 you can still catch R1, but most
departures in the following half hour miss it. Both median times
in the later window are missing.

## Build one graph

[Install the CLI](installation.md) or use the executable bundled with
the Python package. For a quick run with Cargo alone, `./scripts/demo`
builds the same graph and prints the responses in the next step.

```sh
D=$(mktemp -d)
mkdir "$D/input"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/input/"
viafold validate "$D/input/fixture.zip"
viafold build "$D/input" "$D/example.viafold"
```

The validator reports zero issues in every category. A clean report
alone cannot establish that the stops are connected or that service
runs on a particular date. The next requests check both.

<picture>
  <source media="(max-width: 640px)" srcset="assets/inputs-narrow.svg">
  <img src="assets/inputs.svg" alt="The OpenStreetMap grid has 121 crossings. Two GTFS trips connect Alpha, Transfer and Bravo. Linking all three stops gives 446 directed edges.">
</picture>

Both the matrix and the route use this graph. The 220 street
segments allow travel in both directions. Three pairs of links
connect the stops to their crossings. That gives 124 vertices and
446 directed edges. The diagonal lines show the order of the stops.
The feed has no bus shapes.

## Compare a departure with a deadline

```sh
viafold stream "$D/example.viafold" < examples/transfer.ndjson
```

Open the [three requests](../examples/transfer.ndjson) alongside the
output. They use 15 July 2026, a five-minute walk limit, a one-hour
trip budget and at most two boardings. Coordinates are longitude first.
The [service clock](protocol.md#convert-a-service-clock) converts
07:55 local time to `28500` on this date.

| Request | Output | Interpretation |
| --- | --- | --- |
| `matrix` at 07:55 and 08:00 | `[15,35]`, then `[null,null]`, then `end` with two rows | At 08:00 the first vehicle leaves before the traveler can board |
| `route` from 07:55 | `arrival_s = 30601` | The traveler reaches the destination at 08:30:01 |
| `route` arriving by 08:30:01 | `departure_s = 28738` | The traveler can leave as late as 07:58:58 |

**08:30 is too early.** The second bus reaches Bravo at 08:30:00.
It takes one more second to reach the destination. The matrix reports
whole minutes. Check the actual arrival against the deadline.

<picture>
  <source media="(max-width: 640px)" srcset="assets/transfer-narrow.svg">
  <img src="assets/transfer.svg" alt="R1 leaves Alpha at 08:00 and reaches Transfer at 08:10. After five minutes R2 leaves at 08:15 and reaches Bravo at 08:30.">
</picture>

The wait at Transfer lasts five minutes. The first
boarding requires 61 seconds of margin after the one-second walk.
See the [event-by-event calculation](accuracy.md#check-a-scheduled-trip).
To check both deadlines in a batch, run

```sh
viafold stream "$D/example.viafold" < examples/deadlines.ndjson
```

Inspect `cells[1]` for `origin = 0` in the first three rows. The
deadlines are 08:30:00, 08:30:01 and 08:30:00. Their statuses are
`unreachable`, `found` and `unreachable`. The repeated deadline keeps
its input position. Wait for the terminal `end` record before using
the batch. A query error invalidates partial rows.

## Use the same graph in Python or Rust

Choose whichever interface you have installed. The [Python](../examples/transfer.py)
and [Rust](../examples/transfer.rs) clients each load the graph once,
read the two matrix rows and ask for the last feasible departure.

```sh
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB examples/transfer.py "$D/example.viafold"
```

```sh
cargo run --locked --example transfer -- "$D/example.viafold"
```

The Python example expects a matching [wheel](installation.md#build-from-source)
in `dist/`. Both clients print `28738` and `30601` for the two clocks.
The final false value means the transit events used published times.
The walks are still modeled.

## Measure the effect of a closure

Suppose there are three jobs at Transfer and five at Bravo. How many
are accessible from Alpha at 07:55 if R2 stops running?

```sh
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB examples/service_change.py "$D/example.viafold"
```

The [Python example](../examples/service_change.py) converts local
times, evaluates both scenarios and checks two arrival deadlines.
The default [accessibility rule](protocol.md#accessibility) counts
destinations reached strictly before each cutoff, in seconds.

| Service | 15 min | 16 min | 35 min | 36 min |
| --- | ---: | ---: | ---: | ---: |
| R1 and R2 | 0 | 3 | 3 | 8 |
| R2 closed | 0 | 3 | 3 | 3 |

Closing R2 costs access to five jobs at 36 minutes. The filter applies
to a single request. The final deadline check uses both lines again
without rebuilding or reopening the graph.

For a real analysis, [check the service calendar and projections](README.md#build-and-operate),
record assumptions about estimates and [save the results](export.md).
Keep the input files, graph and results outside source control.

## Trace passengers, vehicles and reachable areas

Use the [same graph for four analyses](../examples/analyze_transfer.py).

```sh
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB examples/analyze_transfer.py "$D/example.viafold"
```

The example reads [contours](computations.md#map-reachable-areas)
from the largest cutoff to the smallest at 40, 20 and 5 minutes.
Twelve passengers travel from Alpha to Bravo at 07:55. Each bus
carries all twelve on its own segment. The [fleet](service.md)
has two assigned vehicles and only one in service at the peak.
The [Parquet file](export.md) holds four matrix cells, including
the two missing times. The example uses a temporary output directory
and removes the file when it finishes.
