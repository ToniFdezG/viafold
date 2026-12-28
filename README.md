<p align="center"><img src="docs/assets/viafold.png" width="116" height="116" alt="Viafold"></p>

# Viafold

Viafold is a Rust routing engine for **travel-time analysis and detailed
journeys on one network**. Build a graph from OpenStreetMap and optional
GTFS schedules. Load it once to compute a matrix, inspect a transfer,
find a departure that meets a deadline or map reachable destinations.

[Documentation](docs/README.md) · [Install](docs/installation.md) · [Python](docs/python.md) · [CLI](docs/protocol.md) · [HTTP](docs/http.md) · [Rust](examples/transfer.rs) · [Export](docs/export.md)

**Private development release.** The package is installable from this
checkout. Its API and graph format can change. Check the
[release notes](RELEASES.md) before upgrading.

## Try it

With [Rust](https://rustup.rs/) and a system linker, run from the checkout

```sh
./scripts/demo
```

The [demo](examples/transfer.ndjson) builds a disposable graph and
asks three questions in one process. At 07:55 the two destinations are
15 and 35 whole minutes away. At 08:00 both cells are null because the
first bus has already left by the time the traveler reaches its stop.

![Time–stop diagram for routes R1 and R2, with a five-minute transfer](docs/assets/transfer.svg)

The second bus reaches Bravo at 08:30. The final walk takes one second.
To arrive by **08:30:01**, leave at **07:58:58** or earlier. The
[worked example](docs/accuracy.md#check-a-scheduled-trip) explains the
boarding margin and why rounded minutes can hide a missed connection.

Follow the [complete tutorial](docs/first-journey.md) to check both
deadlines, run the same graph from Python or Rust and measure how
closing a line changes access to jobs.

## Choose an interface

| Task | Start with |
| --- | --- |
| Use Python without a Rust installation | Install a [platform wheel](docs/installation.md#install-from-a-wheel) and open one `viafold.Network` per graph |
| Run a local batch | `cargo install --locked --path .` and send one JSON object per line to `viafold stream` |
| Write millions of travel times | [Export Parquet](docs/export.md) directly from Rust, the CLI or Python |
| Share one graph between local processes | [Serve HTTP](docs/http.md) on loopback with bounded workers |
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

See [a complete matrix request](docs/protocol.md#matrix). Coordinates
use longitude first. The clock uses GTFS service seconds measured from local noon minus 12 hours.

## What you can ask

| Operation | Result |
| --- | --- |
| [Route](docs/protocol.md#detailed-route) | Walk, bicycle, drive or scheduled transit with legs, waits, scoped IDs and timing evidence |
| [Through service](docs/protocol.md#staying-on-board) | Stay on board when a vehicle changes line, with the original trip IDs and service dates |
| [Plan](docs/protocol.md#compare-alternatives) | A bounded set of alternatives across time, walking and transfers |
| [Via](docs/protocol.md#visit-a-sequence) | A fixed sequence of activities with durations, time windows and a final deadline |
| [Journey matrix](docs/protocol.md#journey-matrix) | Departure and arrival times, walking, boardings and timing evidence for each pair and deadline |
| [Sampled matrix](docs/protocol.md#matrix) | Independent departure windows, seeded headway draws, percentiles and explicit missing cells |
| [Passenger assignment](docs/assignment.md) | Passenger loads, vehicle occupancy, transfers and passenger-km |
| [Service and fleet](docs/service.md) | Headways, vehicle work, block conflicts, peak demand for vehicles and run assignments |
| [Facilities](docs/protocol.md#facilities-and-catchments) | Site selection, catchments and supply per resident using a single matrix slice |
| [Accessibility](docs/protocol.md#accessibility) | Weighted opportunities by cutoff, using seconds before rounding |
| [Reach](docs/protocol.md#reach) | Sampled travel-time contours as GeoJSON multipolygons |
| [GTFS Realtime](docs/realtime.md) | Dated delays, skipped stops, cancellations and translated alerts from local snapshots |
| [Service clock](docs/protocol.md#convert-a-service-clock) | Convert between local time, UTC, Unix time and service seconds, including daylight saving changes |
| [Stops and routes](docs/catalogue.md) | Find transit locations and lines by name, service date or ID, then check nearby stops and import exclusions |
| [Stop board](docs/protocol.md#check-departures-and-arrivals) | Departures, arrivals, predictions and frequency intervals at a stop |
| [Stop access](docs/protocol.md#walk-to-or-from-stops) | Stops within walking time of a point, including one-way gates and station allowances |
| [Station paths](docs/stations.md) | Directional signs, station transfers, step-free routing and wheelchair boarding rules |
| [Inspect](docs/protocol.md#inspect-a-graph-or-a-trip) | Graph inventory, stop times, service evidence and [street projections](docs/protocol.md#check-projections) |

[Advanced Rust operations](docs/advanced.md) include transit scenarios,
street speed and cycling stress changes, fare frontiers, elevation costs
and per-departure breakdowns.

## How Viafold compares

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

- Use `journey_matrix` or `route` for deadlines. Both exclude estimated
  events by default. `matrix` samples travel times in whole minutes.
- One network has one agency time zone. For [overnight trips](docs/protocol.md#overnight-trips),
  select extended service hours or combine adjacent service dates.
- Street projections and contours can miss barriers. Inspect walking
  geometry and transfer evidence before relying on a journey.
- The [HTTP service](docs/http.md) is for trusted local programs.
  Keep real inputs and passenger data outside the repository.

## Development

[Architecture](ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) ·
[Working agreements](AGENTS.md) · [Security](SECURITY.md) ·
[Roadmap and verification](ROADMAP.md) · [Engineering log](CHANGELOG.md)

The [source map and notices](THIRD_PARTY.md) record the origins of the
adapted modules, their revisions and the changes made in Viafold.
See [license status](LICENSE) before distribution.
