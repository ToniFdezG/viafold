<img src="https://raw.githubusercontent.com/ToniFdezG/viafold/94975c9f55fef7f7f0861d9632860724f3745328/docs/assets/viafold.png" width="84" height="84" alt="Viafold">

# Viafold

Compute **multimodal travel-time matrices in Python** with OpenStreetMap
(OSM) streets and GTFS timetables, then check a journey on the same graph.

[![CI on main](https://img.shields.io/github/actions/workflow/status/ToniFdezG/viafold/ci.yml?branch=main)](https://github.com/ToniFdezG/viafold/actions/workflows/ci.yml) [![Python 3.11 or later](https://img.shields.io/badge/Python-3.11%2B-007ec6)](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/installation.md#install-from-a-wheel) [![MIT license](https://img.shields.io/badge/license-MIT-007ec6)](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/LICENSE)

Find the destinations within 45 minutes, then inspect the walk, wait
and transfers for a single trip. Everything runs locally without a JVM
or a separate routing server.

## Install the preview

Use Python 3.11 or later. We test wheels on
[Ubuntu 24.04, macOS 15 and Windows 2025](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/installation.md#platform-scope).
Match the wheel to your OS and CPU. If you have no matching file,
[build one from source](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/installation.md#build-from-source).
The preview is distributed as a local file.

Use [uv](https://docs.astral.sh/uv/) with a local Python interpreter.
Open an existing project or create an empty folder called `trips`.
Place one verified wheel in `dist/` inside that folder. Existing
projects need their other dependencies available offline. If your
cache is read-only, start each command with `uv --no-cache`.
To keep an installed Python 3.13 interpreter, add `--python 3.13`
to both `uv init` and `uv add`.

On macOS and Linux this checks for `pyproject.toml` before
initializing a project. Run the whole block.

```sh
if [ ! -f pyproject.toml ]; then
  uv init --bare --offline
fi
uv add --offline ./dist/*.whl
```

On Windows, check the project folder for `pyproject.toml`. Run
`uv init --bare --offline` only if that file is missing. Then run
`uv add --offline` followed by the path to the wheel in `dist/`.

The wheel includes the Python API, a native executable and the
[synthetic inputs with notices](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/python/viafold/_example_data/NOTICE.txt).
You can run the example offline without a compiler or a source checkout.

## Can I reach Bravo by 08:30?

Save this [example](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/first_matrix.py) as `trip.py` in your project and run

`uv run --offline python trip.py`

`viafold.example_network()` builds one temporary graph for both departures
and the detailed route. The date is
15 July 2026. Times are service seconds and points are longitude first.

```python
import viafold as vf

day = 20260715
alpha = (-77.05, 38.900)
transfer = (-77.04, 38.905)
bravo = (-77.03, 38.910)
places = [transfer, bravo]
starts = [28500, 28800]
labels = ["07:55", "08:00"]
columns = "[Transfer, Bravo]"
limits: vf.Limits = {
    "walk_minutes": 5,
    "trip_minutes": 60,
    "rides": 2,
}

with vf.example_network() as net:
    rows = net.matrix(
        date=day,
        departures_s=starts,
        origins=[alpha],
        destinations=places,
        limits=limits,
    )
    print("Minutes to", columns)
    for at, row in zip(
        labels,
        rows,
        strict=True,
    ):
        print(at, row["minutes"])

    trip = net.route(
        date=day,
        at_s=starts[0],
        origin=alpha,
        destination=bravo,
        limits=limits,
    )
    if trip is not None:
        end = trip["arrival_s"]
        clock = net.clock(
            date=day,
            times=[
                {"at_s": end},
            ],
        )
        times = clock["times"]
        stamp = times[0]["local"]
        print("Arrival", stamp)
```

```text
Minutes to [Transfer, Bravo]
07:55 [15, 35]
08:00 [None, None]
Arrival 2026-07-15T08:30:01-04:00
```

**The 07:55 trip misses the appointment by one second.** The matrix
shows whole minutes. R2 arrives at Bravo at 08:30:00 and the last
walk takes one second.

**At 08:00 neither destination is reachable.** The walk to the
first bus takes one second and boarding requires another 61 seconds
of margin. To catch R1 at 08:00 you must leave by 07:58:58.
No later bus runs and neither walk fits the five-minute limit.
Each `None` means there is no feasible trip under these rules.

## Follow the transfer

Viafold links the three stops to an 11 by 11 grid of street crossings.
The diagonal lines show stop order. Both searches use the
[same street links and timetable](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/first-journey.md#build-one-graph).

![OSM provides 121 crossings. Two GTFS trips connect Alpha, Transfer and Bravo. Linking the stops produces one graph with 446 directed edges.](https://raw.githubusercontent.com/ToniFdezG/viafold/94975c9f55fef7f7f0861d9632860724f3745328/docs/assets/inputs-narrow.svg)

R1 leaves Alpha at 08:00 and reaches Transfer at 08:10. Wait five minutes
and take R2 at 08:15. [Check both deadlines](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/first-journey.md#compare-a-departure-with-a-deadline)
to see the effect of the last walk.

![The clock advances downwards. R1 runs from 08:00 to 08:10 and R2 from 08:15 to 08:30. The street walks lie outside the chart.](https://raw.githubusercontent.com/ToniFdezG/viafold/94975c9f55fef7f7f0861d9632860724f3745328/docs/assets/transfer-narrow.svg)

## What changes if R2 closes?

There are three jobs at Transfer and five at Bravo. Append this
block to `trip.py` and run it again. It uses the same points and
limits to count jobs reachable from Alpha in **under 36
minutes** at 07:55. [Close R2](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/service_change.py) for the second
request only.

```python
r2: vf.RouteKey = {
    "feed": "fixture",
    "route": "R2",
}
closed: vf.Limits = {
    **limits,
    "route_filter": {
        "exclude": [r2],
    },
}
totals = [[3, 5]]
cases = [
    ("Both lines", limits),
    ("R2 closed", closed),
]

with vf.example_network() as net:
    for label, rules in cases:
        jobs = net.accessibility(
            date=day,
            departures_s=[28500],
            origins=[alpha],
            destinations=places,
            limits=rules,
            opportunities=totals,
            cutoffs=[36],
        )
        for row in jobs:
            (n,) = row["values"]
            print(label, n)
```

```text
Both lines 8.0
R2 closed 3.0
```

The calculation checks travel seconds at each destination. With both
lines running, the [map](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/computations.md#map-reachable-areas) shows
0, 3 and 8 jobs at 5, 20 and 40 minutes. A marks Alpha, X Transfer and
B Bravo. The contours approximate the area between sampled cells.
Use the point calculation for counts near a boundary.

![With both buses running, a reachable area appears around Alpha at 5 minutes, Transfer at 20 minutes and Bravo at 40 minutes.](https://raw.githubusercontent.com/ToniFdezG/viafold/94975c9f55fef7f7f0861d9632860724f3745328/docs/assets/reach-narrow.svg)

## Use local data

Put an [OSM PBF and a GTFS Schedule ZIP](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/installation.md#your-first-network)
in `input/`. Name the ZIP `service.zip` for this example. Use a fresh
output file and check the feed diagnostics and build warnings.
Save the block as `local.py` and run

`uv run --offline python local.py`

```python
import viafold as vf

feed = "input/service.zip"
report = vf.validate_gtfs(feed)
if report["high"]:
    issues = report["issues"]
    raise ValueError(issues)

file = "network.viafold"
notes = vf.build("input", file)
if notes:
    print(notes)
with vf.Network(file) as net:
    info = net.info()
    linked = info["linked_stops"]
    total = info["stops"]
    print(
        "Linked stops", linked,
        "of", total,
    )
```

To query the saved graph, replace both calls to `vf.example_network()`
in `trip.py` with `vf.Network("network.viafold")`. The GTFS ZIP name
without `.zip` identifies the feed. If you reuse the example timetable
as `service.zip`, change `"feed": "fixture"` to `"feed": "service"`
in the R2 filter. For other feeds use their own route IDs.

Choose a `YYYYMMDD` date with service in your feed, including calendar exceptions.
Replace each point with **(longitude, latitude)** in degrees.
[Convert local times](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/python.md#convert-a-local-time) with
`net.clock()` before querying, especially on clock-change days.

## Choose a calculation

For a fixed departure, use `route()` or `journey_matrix()`.
The sampled `matrix()` can miss a later vehicle that arrives first
on the same pattern. It also samples frequencies marked `exact_times=1`.
It can count a transfer that GTFS forbids or whose minimum time
exceeds the available interval. These limits affect `accessibility()` counts.
For a cutoff at a specific departure, compare `journey_durations()`
with the limit in seconds.

| Question | Python example | Result |
| --- | --- | --- |
| How long to each stop? | [`matrix()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/first_matrix.py) | Whole minutes or `None` |
| Can I arrive on time? | [`route()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/first_matrix.py) | Service seconds and legs, or `None` |
| Which areas can I reach? | [`reach()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/analyze_transfer.py) | GeoJSON isochrones by minute cutoff |
| How many jobs? | [`accessibility()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/service_change.py) | Weighted counts |
| How many riders? | [`assign()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/analyze_transfer.py) | Passenger weight per segment |
| How many vehicles? | [`fleet()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/analyze_transfer.py) | Assigned and peak vehicles |
| Can I save the matrix? | [`export_matrix()`](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/examples/analyze_transfer.py) | Parquet or CSV with nullable minutes |

A local `Network` accepts one active query at a time. Finish each
iterator before the next request. Use an explicit `output_dir`
for exports. For concurrent reads, [share a graph across threads](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/python.md#share-one-graph-across-threads).
The HTTP service is read-only. Check [migration guidance](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/migration.md)
for differences in clocks, limits and estimates.

## Check the evidence

### Travel-time matrices with R5

We counted destinations within 45 minutes of each origin using
Viafold `9e12058` and R5 7.6. At 08:10 the counts agreed across
the São Paulo sample. In Porto Alegre, Viafold reached fewer
destinations than R5 from 17 of 1,227 origins. Run
`scripts/compare_r5r.R` from the Viafold source to check the
example data supplied by r5r 2.5.0.

For capacity planning, see the [timing and memory measurements](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/reference-checks.md#startup-and-first-matrix).
On a private network with one feed, the Viafold command (`bb26fa3`) used 88 MiB
of peak resident memory for a series of 200 × 200 matrices. R5 via r5r
used 1,597 MiB including R and Java. This historical test measured the
routing processes and excluded the Python client.

### Journey planning with OpenTripPlanner

On a network with frequency service, Viafold and OpenTripPlanner 2.10.0
each found a journey for 68 of 72 requests. They shared 64 successes.
Each found four journeys the other missed. Compare the
[waiting assumptions](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/reference-checks.md#what-changes-with-the-wait-policy)
and [search settings](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/migration.md#from-opentripplanner)
before migrating a workload.

[Python API](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/python.md#methods) · [Examples](https://github.com/ToniFdezG/viafold/tree/94975c9f55fef7f7f0861d9632860724f3745328/examples) ·
[Agent skill](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/docs/agents.md) ·
[Source](https://github.com/ToniFdezG/viafold) · [Issues](https://github.com/ToniFdezG/viafold/issues) ·
[Release notes](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/RELEASES.md) · [Licenses](https://github.com/ToniFdezG/viafold/blob/94975c9f55fef7f7f0861d9632860724f3745328/THIRD_PARTY.md)
