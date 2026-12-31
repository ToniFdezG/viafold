<p align="center"><img src="docs/assets/viafold.png" width="116" height="116" alt="Viafold"></p>

<p align="center">
  <a href="https://github.com/ToniFdezG/viafold/actions/workflows/ci.yml"><img src="https://github.com/ToniFdezG/viafold/actions/workflows/ci.yml/badge.svg?branch=main" alt="Verify Viafold on main"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-007ec6" alt="MIT license"></a>
  <a href="https://pypi.org/project/viafold/"><img src="https://img.shields.io/pypi/v/viafold" alt="Viafold on PyPI"></a>
  <a href="https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0"><img src="https://img.shields.io/badge/CLI-v0.1.0-007ec6?logo=github" alt="Download the standalone Viafold CLI v0.1.0 from GitHub Releases"></a>
  <a href="docs/installation.md#platform-scope"><img src="https://img.shields.io/badge/OS-Linux%20%C2%B7%20macOS%20%C2%B7%20Windows-007ec6" alt="Supported downloads for Linux x86-64, macOS arm64 and Windows x86-64"></a>
  <br>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-1.97%2B-007ec6" alt="Rust 1.97 or later"></a>
  <a href="docs/python.md"><img src="https://img.shields.io/badge/Python-3.11%2B-007ec6" alt="Python 3.11 or later"></a>
  <a href="docs/http.md"><img src="https://img.shields.io/badge/API-local%20HTTP-007ec6" alt="Local HTTP API"></a>
  <a href="docs/docker.md"><img src="https://img.shields.io/badge/Docker-0.1.0--r1-007ec6?logo=docker&amp;logoColor=white" alt="Docker image 0.1.0-r1 for Linux AMD64 and ARM64"></a>
  <a href="docs/docker.md#serve-on-a-private-compose-network"><img src="https://img.shields.io/badge/Compose-mTLS-007ec6" alt="Serve Viafold on a private Compose network with mutual TLS"></a>
  <br>
  <a href="docs/installation.md#your-first-network"><img src="https://img.shields.io/badge/input-OSM%20%2B%20GTFS-087f73" alt="Build a network from OSM and optional GTFS feeds"></a>
  <a href="docs/realtime.md"><img src="https://img.shields.io/badge/GTFS%20Realtime-snapshots-087f73" alt="Apply local GTFS Realtime snapshots"></a>
  <a href="docs/export.md#write-a-file"><img src="https://img.shields.io/badge/tables-Parquet%20%2B%20CSV-087f73" alt="Export tables to Parquet or CSV"></a>
  <a href="docs/protocol.md#reach"><img src="https://img.shields.io/badge/isochrones-GeoJSON-087f73" alt="Generate isochrones in GeoJSON"></a>
  <br>
  <a href="docs/protocol.md#matrix"><img src="https://img.shields.io/badge/matrices-percentiles-087f73" alt="Compute travel-time matrices and percentiles"></a>
  <a href="docs/protocol.md#journey-matrix"><img src="https://img.shields.io/badge/journeys-arrive%20by-087f73" alt="Find departures that meet arrival deadlines"></a>
  <a href="docs/protocol.md#accessibility"><img src="https://img.shields.io/badge/accessibility-cutoffs-087f73" alt="Measure access to destinations within time limits"></a>
  <a href="docs/assignment.md"><img src="https://img.shields.io/badge/passenger-loads-087f73" alt="Assign passengers to services and check vehicle loads"></a>
  <a href="docs/service.md"><img src="https://img.shields.io/badge/fleet-sizing-087f73" alt="Estimate how many vehicles the timetable needs"></a>
  <br>
  <a href="docs/README.md"><img src="https://img.shields.io/badge/docs-guides-078566" alt="Documentation and guides"></a>
  <a href="#try-it"><img src="https://img.shields.io/badge/demo-offline-078566" alt="Run the bundled example offline"></a>
  <a href="docs/agents.md"><img src="https://img.shields.io/badge/agents-Viafold%20skill-078566" alt="Install the Viafold skill for coding agents"></a>
  <a href="docs/graphs.md"><img src="https://img.shields.io/badge/graphs-on%20demand-078566" alt="Load independent graphs on demand in one service"></a>
  <a href="#how-viafold-compares"><img src="https://img.shields.io/badge/compare-R5%20%2B%20OTP-078566" alt="Compare Viafold with R5 and OpenTripPlanner"></a>
</p>

# Viafold

Viafold is a multimodal routing engine written in Rust. Compute
**travel-time matrices, accessibility and detailed journeys** on one
graph built from OpenStreetMap (OSM) and optional GTFS schedules.
Use the same graph from Python, Rust, the command line or a local HTTP client.

Run locally without a JVM or a separate routing server. Find which
destinations are within 45 minutes, then inspect the walk, wait and
transfers for a single trip.

[Try it](#try-it) · [How it works](docs/computations.md) · [Documentation](docs/README.md) · [Install](docs/installation.md) · [Python](docs/python.md) · [CLI](docs/protocol.md) · [Docker](docs/docker.md) · [HTTP](docs/http.md) · [Rust](examples/transfer.rs) · [Export](docs/export.md) · [Compare with R5 and OTP](#how-viafold-compares)

[Run Viafold in Docker](#start-with-docker), install [Viafold 0.1.0 from PyPI](https://pypi.org/project/viafold/0.1.0/)
or [download the standalone CLI](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0).
All three include the same synthetic trip. Check [platform support](docs/installation.md#platform-scope)
or [build from source](docs/installation.md#build-from-source).
The API and graph format can change before 1.0. See the
[release notes](RELEASES.md) before upgrading.
Viafold uses the [MIT License](#license).

## What it computes

### Travel times and journeys

- **[Travel-time matrices](docs/protocol.md#matrix).** Measure every
  origin–destination pair on foot, by bicycle, by car or by walking
  and public transport. Sample several departure times, vary the wait
  for frequency services and compare percentiles. Keep missing trips
  in the results.
- **[Departure and arrival times](docs/protocol.md#journey-matrix).**
  Look up arrival times or find the latest start that meets a deadline.
  Inspect departure, arrival and walking times in seconds, along with
  boardings and evidence for each pair.
- **[Itineraries](docs/protocol.md#detailed-route).** Inspect the stops,
  lines, geometry, waits and transfers of one journey. Choose how
  to [estimate waits](docs/computations.md#estimate-a-wait-between-vehicles)
  on services without a fixed timetable. Compare
  [alternatives at a single time](docs/protocol.md#compare-alternatives)
  or [sample a range of departures](docs/protocol.md#sample-a-journey-window).
  Follow a
  [through service](docs/protocol.md#staying-on-board) or fit a
  [sequence of visits](docs/protocol.md#visit-a-sequence) into opening hours.
- **[Individual samples](docs/advanced.md#inspect-individual-samples) and
  [fares](docs/advanced.md#compare-time-and-fare) in Rust.** Break each
  departure down into access, wait, ride, transfer and egress time.
  Supply fare rules to see how much time a larger budget can save.

### Access to places

- **[Isochrones](docs/protocol.md#reach).** Trace the area reachable
  within each time budget from a sampled travel-time surface. Export
  the contours as GeoJSON. Rust can also return reachable street segments.
- **[Accessibility](docs/protocol.md#accessibility).** Count jobs, school
  places or other opportunities reachable from each origin. Compare
  several cutoffs at once or reduce the weight of distant destinations
  with [decay functions](docs/computations.md#weight-the-destinations).
- **[Facilities and catchments](docs/facilities.md).** Choose sites to
  improve coverage, reduce total travel time or shorten the longest trip.
  Account for existing sites, test capacity limits and measure the
  supply available to nearby residents.

<picture>
  <source media="(max-width: 640px)" srcset="docs/assets/reach-narrow.svg">
  <img src="docs/assets/reach.svg" alt="At 5, 20 and 40 minutes from Alpha, the reachable areas contain zero, three and eight jobs">
</picture>

At 07:55, a five-minute walk covers the area around Alpha. The first
bus opens up three jobs near Transfer. After the second bus, five more
are within reach at Bravo. [Reproduce the maps and counts](docs/computations.md#map-reachable-areas).

### Public transport operations

- **[Stops, lines and timetables](docs/catalogue.md).** Find nearby
  stops, check which lines serve them on a date and inspect
  [arrivals and departures](docs/protocol.md#check-departures-and-arrivals).
  Check [walking access](docs/protocol.md#walk-to-or-from-stops) and
  [step-free station paths](docs/stations.md) separately. Start a trip
  [at a known entrance](docs/stations.md#start-at-a-known-entrance)
  when the passenger is already at the gate.
- **[Service and fleet](docs/service.md).** Measure headways, running
  times, speeds, vehicle-hours and vehicle-kilometres by line and time
  band. Use vehicle blocks or terminal connections to estimate the
  number of vehicles needed.
- **[Passenger assignment](docs/assignment.md).** Follow demand through
  boardings, transfers and alightings. Measure loads per vehicle and
  segment, compare them with capacity and identify overloads. Estimate
  [how riders split across services](docs/frequency-assignment.md) when
  they take the first suitable line.
- **[Real-time updates](docs/realtime.md).** Apply dated delays, skipped
  stops and cancellations from GTFS Realtime. Inspect translated alerts
  and distinguish predictions from scheduled events.
- **[Scenarios](docs/advanced.md#test-a-service-change).** Test a line
  closure on a single request. In Rust, add stops and routes, change
  frequencies, alter street speeds or adjust cycling stress while
  retaining the original graph. [Elevation models](tests/elevation.rs)
  use a supplied raster to account for slopes.

## Try it

### Start with Docker

With Docker running Linux containers on AMD64 or ARM64, try the
two-bus trip in an empty directory. Docker downloads the public image
on first use. The calculation runs offline.

```sh
docker run --rm --network none --read-only ghcr.io/tonifdezg/viafold:0.1.0-r1 demo
```

The first two records give `[15, 35]` and `[null, null]` minutes.
The traveler misses the first bus at the later departure. An end record
confirms both rows. Two journeys then give the exact times. See
[how to use your own data](docs/docker.md#use-your-own-network) or
[start a private service with Compose](docs/docker.md#serve-on-a-private-compose-network).

### Compute a multimodal travel-time matrix in Python

With Python 3.11 or later, run `uv add "viafold==0.1.0" --no-build`
in your [uv project](docs/installation.md#from-pypi). In an empty
directory, run `uv init --bare` first. Start Python with
`uv run --offline --no-sync python`. You can also
[use pip in a virtual environment](docs/installation.md#in-an-existing-virtual-environment)
or [install a local wheel](docs/installation.md#from-a-local-file).
[Open the Jupyter notebook](docs/installation.md#open-the-notebook)
to map both departures and see why a transfer fails by one second.

This example runs offline with a synthetic OpenStreetMap grid and GTFS
timetable. Each row gives the departure in service seconds and the
minutes to Transfer and Bravo, in that order.

```python
import viafold as vf

day = 20260715
origin = (-77.05, 38.900)
places = [(-77.04, 38.905), (-77.03, 38.910)]
limits = {"walk_minutes": 5, "trip_minutes": 60, "rides": 2}

with vf.example_network() as net:
    for row in net.matrix(
        date=day, departures_s=[28500, 28800],
        origins=[origin], destinations=places, limits=limits,
    ):
        print(row["departure_s"], row["minutes"])
```

```text
28500 [15, 35]
28800 [None, None]
```

[Check the exact arrival](examples/first_matrix.py),
[switch to local data](docs/installation.md#your-first-network)
or [use the Viafold skill](docs/agents.md) with a coding assistant.

### Run the same trip from the command line

Use the [Docker command](#start-with-docker) above or the two commands
in the [standalone ZIP](docs/installation.md#try-the-bundled-cli-example).
For a local [source build](docs/installation.md#build-from-source),
run `./scripts/demo` from the repository root.

The [demo](examples/transfer.ndjson) builds a disposable graph and
asks three questions in one process. At 07:55 the two destinations are
15 and 35 whole minutes away. At 08:00 both cells are null because the
first bus has already left by the time the traveler reaches its stop.

<picture>
  <source media="(max-width: 640px)" srcset="docs/assets/transfer-narrow.svg">
  <img src="docs/assets/transfer.svg" alt="R1 leaves Alpha at 08:00 and reaches Transfer at 08:10. After five minutes R2 leaves at 08:15 and reaches Bravo at 08:30.">
</picture>

The second bus reaches Bravo at 08:30. The final walk takes one second.
To arrive by **08:30:01**, leave at **07:58:58** or earlier. The
[worked example](docs/accuracy.md#check-a-scheduled-trip) explains the
boarding margin and why rounded minutes can hide a missed connection.

Follow the [complete tutorial](docs/first-journey.md) to check both
deadlines, run the same graph from Python or Rust and measure how
closing a line changes access to jobs.

## How it works

Viafold links the OpenStreetMap street network to stops and scheduled
trips in GTFS. Save that graph once and reuse it across interfaces.
The [illustrated guide](docs/computations.md) follows the same two
buses from a street projection to a matrix, a deadline and a passenger
load. The [architecture](ARCHITECTURE.md) covers the search algorithms
and memory layout.

<picture>
  <source media="(max-width: 640px)" srcset="docs/assets/window-narrow.svg">
  <img src="docs/assets/window.svg" alt="Five departure minutes produce a median of 14 minutes to Transfer and 34 to Bravo. Both 90th percentiles are missing">
</picture>

In this five-minute window, the first four starts catch R1. At 07:59
it is too late, even though R1 leaves at 08:00. That missing trip
occupies the last rank in both columns. The median is finite and
the 90th percentile is `null`.

## Choose an interface

| Task | Start with |
| --- | --- |
| Use Python without a Rust installation | Install a [platform wheel](docs/installation.md#install-from-a-wheel) and open one `viafold.Network` per graph |
| Share one graph across Python threads | Use [viafold.serve](docs/python.md#share-one-graph-across-threads) or connect to a running service with `viafold.HttpNetwork` |
| Run a local batch | [Install the CLI](docs/installation.md#install-the-standalone-command) and send one JSON object per line to `viafold stream` |
| Write millions of travel times | [Export Parquet](docs/export.md) directly from Rust, the CLI or Python |
| Share one graph between local processes | [Serve HTTP](docs/http.md#limit-connections) on loopback with limits on connections, workers and threads |
| Embed search in Rust | [Load an Engine](docs/installation.md#embed-rust) and reuse it across calls |

For a local network, place one `.osm.pbf` and the matching static GTFS
archives in an input directory. Use a new graph path. Each query must
use coordinates and a service day covered by your data.

```sh
viafold validate input/operator.zip
viafold build input region.viafold
echo '{"op":"info"}' | viafold stream region.viafold
viafold export region.viafold times.parquet < matrix.json
```

For repeated builds, choose a dedicated file and use
[`viafold build input service.viafold --reuse`](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
to check sources and options before reusing the graph.

See [a complete matrix request](docs/protocol.md#matrix). Coordinates
use longitude first. The clock uses GTFS service seconds measured from local noon minus 12 hours.

## How Viafold compares

[Explore the performance history](https://tonifdezg.github.io/viafold/).
Compare a commit with its parent or a release on the same machine.
Check reachable trips alongside CLI and HTTP latency, CPU and peak
memory. The [synthetic workloads](docs/performance.md) are separate
from the comparisons with other engines below.

### Travel-time matrices with R5

**How long does a matrix take?** We timed complete matrices from
`viafold stream` (`bb26fa3`) and R5 7.6 through r5r 2.5.0 on macOS
ARM64. Each engine loaded its own graph and used two routing threads.
The median and 95th percentile cover 36 warm calls per row, nine from
each of four runs. Peak memory includes R and Java for r5r.

| Matrix and engine | Median | p95 | Peak memory |
| --- | ---: | ---: | ---: |
| 200 × 200 · Viafold | 52 ms | 55 ms | 88 MiB |
| 200 × 200 · r5r | 432 ms | 479 ms | 1,597 MiB |
| 40 × 40 · Viafold | 81 ms | 98 ms | 283 MiB |
| 40 × 40 · r5r | 1,148 ms | 1,250 ms | 3,078 MiB |

The [historical benchmark](docs/reference-checks.md#sampled-matrices-with-r5r)
used two private networks. The smaller matrix ran on the larger network
with six feeds and frequency service. The clients handle output
differently. See [CPU time, startup and variation across runs](docs/reference-checks.md#startup-and-first-matrix).

**How many destinations are within 45 minutes?** You can
[repeat this check](docs/reference-checks.md#reproduce-the-r5r-examples)
with the two networks included in r5r. At 08:10 the counts for the
Viafold preview (`9e12058`) and R5 agreed
at every origin in the São Paulo sample. In Porto Alegre, Viafold
reached fewer destinations from 17 of 1,227 origins. The largest
difference was 36 destinations at one origin. A [directional walk
test](docs/reference-checks.md#trace-the-one-way-approach) with the
published 0.1.0 traced the difference to one escalator on that map.

### Journey planning with OpenTripPlanner

**Which requests did each planner solve?** We replayed 240 departure
requests and arrival deadlines with `9e12058` against archived OTP
2.10.0 responses. We counted a request once if at least one itinerary
met the limits, including estimated times.

| Service | Both | Viafold only | OTP only | Neither |
| --- | ---: | ---: | ---: | ---: |
| Scheduled | 61 | 1 | 4 | 6 |
| Frequency-based | 64 | 4 | 4 | 0 |
| Mapped stations | 86 | 3 | 0 | 7 |

On the frequency network, both planners found 68 trips but disagreed
on eight requests. Even where both found a trip, the assumed wait
mattered. Changing Viafold from half to a full service interval reduced
the median time gap from 341 to 69 seconds with the other settings held
fixed. [See the policies and all three networks](docs/reference-checks.md#replay-the-preview-against-otp).

OTP searched a 30-minute window and sometimes retried a walk.
Viafold searched at a fixed time. See how the [historical server timings](docs/reference-checks.md#timing-only-requests-solved-by-both-planners)
change when we time only the requests both planners solved.

### Features and interfaces

| Engine | Journey planning | Network analysis | Interfaces |
| --- | --- | --- | --- |
| **Viafold** | Multimodal routes, arrival deadlines, ordered visits, step-free access, stop and line search, departure boards and real-time updates | Matrices, travel-time percentiles, isochrones, accessibility, facility location, passenger assignment and fleet planning | Rust, Python, CLI, HTTP |
| [OpenTripPlanner 2](https://docs.opentripplanner.org/en/latest/) | Multimodal routes, shared mobility, real-time updates and alerts | [Recommends R5 for travel-time analysis](https://docs.opentripplanner.org/en/latest/Analysis/) | [GraphQL](https://docs.opentripplanner.org/en/latest/apis/GTFS-GraphQL-API/) |
| [r5r](https://github.com/ipea/r5r) ([R5](https://github.com/conveyal/r5)) | Detailed itineraries, transfers and fares | Departure and arrival matrices, travel-time breakdowns and access to opportunities | R |
| [MOTIS](https://github.com/motis-project/motis) | Multimodal routes, real-time updates and shared mobility | [Reachable stops and one-to-many street routing](https://github.com/motis-project/motis/blob/master/openapi.yaml) | REST |
| [Valhalla](https://valhalla.github.io/valhalla/) | Turn-by-turn directions and map matching | Time and distance matrices, isochrones | C++, [Python](https://github.com/valhalla/valhalla#via-python-bindings), CLI, HTTP |

Viafold runs journey planning and network analysis on one graph.
Existing r5r and OpenTripPlanner clients need an adapter for the
[Viafold API](docs/protocol.md). See [how to migrate a workload](docs/migration.md),
[why journey times differ](docs/accuracy.md)
and [native CPU, memory and accuracy results](docs/measurements.md#native-results-on-two-networks).

## Limits that matter

- Use `route` or `journey_matrix` for deadlines. For elapsed seconds
  alone use [`journey_durations`](docs/protocol.md#duration-only).
  All three exclude estimated events by default. `matrix` samples
  travel times in whole minutes. In 0.1.0 it can miss a later vehicle
  that arrives first. Unpriced matrices in this source tree compare
  scheduled arrivals at each stop. The sampled matrix still draws
  offsets on exact periods and can count
  transfers forbidden by GTFS. See how each affects [accessibility
  counts](docs/accuracy.md#choose-between-sampled-and-scheduled-times).
- One network has one agency time zone. For [overnight trips](docs/protocol.md#overnight-trips),
  select extended service hours or combine adjacent service dates.
- Street projections and contours can miss barriers. Inspect walking
  geometry and transfer evidence before relying on a journey.
- The [HTTP service](docs/http.md) is for trusted local programs.
  Keep real inputs and passenger data outside the repository.

## Development

[Get help](SUPPORT.md) · [Code of conduct](CODE_OF_CONDUCT.md) ·
[Cite a release](docs/reference-checks.md#cite-a-reproducible-result)

[Architecture](ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) ·
[Working agreements](AGENTS.md) · [Security](SECURITY.md) ·
[Roadmap and verification](ROADMAP.md) · [Engineering log](CHANGELOG.md)

For the latest verified results and open work, start at the
[project checkpoint](ROADMAP.md#project-checkpoint).

## License

Viafold's original code and documentation are available under the
[MIT License](LICENSE). Keep the copyright and permission notice with
copies or substantial portions of the software.

Adapted code, bundled data and dependencies retain their own terms.
See [source revisions, modifications and notices](THIRD_PARTY.md)
before redistributing a build. Check the terms of any map or transit
data you supply separately.
