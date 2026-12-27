<p align="center"><img src="docs/assets/viafold.png" width="116" height="116" alt="Viafold"></p>

# Viafold

Viafold is a Rust routing engine for **travel-time analysis and detailed
journeys on one network**. Build a graph from OpenStreetMap and optional
GTFS schedules. Load it once to compute a matrix, inspect a transfer,
find a departure that meets a deadline or map reachable destinations.

[Install](docs/installation.md) · [Python](docs/python.md) · [CLI](docs/protocol.md) · [HTTP](docs/http.md) · [Rust](examples/transfer.rs) · [Parquet and CSV](docs/export.md)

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
boarding margin and why a matrix cell cannot certify a deadline.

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
| [Plan](docs/protocol.md#compare-alternatives) | A bounded set of alternatives across time, walking and transfers |
| [Via](docs/protocol.md#visit-a-sequence) | A fixed sequence of activities with durations, time windows and a final deadline |
| [Matrix](docs/protocol.md#matrix) | Independent departure windows, seeded headway draws, percentiles and explicit missing cells |
| [Accessibility](docs/protocol.md#accessibility) | Weighted opportunities by cutoff, using seconds before rounding |
| [Reach](docs/protocol.md#reach) | Sampled travel-time contours as GeoJSON multipolygons |
| [GTFS Realtime](docs/realtime.md) | Dated delays, skipped stops, cancellations and translated alerts from local snapshots |
| [Inspect](docs/protocol.md#inspect-a-graph-or-a-trip) | Graph inventory, stop times, service evidence and [street projections](docs/protocol.md#check-projections) |

[Advanced Rust operations](docs/advanced.md) include transit scenarios,
street speed and cycling stress changes, fare frontiers, elevation costs
and per-departure breakdowns.

## How Viafold compares

These are documented use cases and integration choices as reviewed on
2026-12-27. The project links lead to the primary documentation. This
table is a feature guide. Performance measurements require the same
inputs, hardware, policies and answer checks.

| Engine | Typical workload | Analysis and journey features | Integration |
| --- | --- | --- | --- |
| **Viafold** | Local analysis followed by second-level trip checks | Percentile matrices, accessibility, contours, transfer evidence, deadlines, ordered visits and GTFS Realtime snapshots | Rust, Python wheel, CLI, local HTTP, Parquet and CSV |
| [r5r](https://github.com/ipea/r5r) and [R5](https://github.com/conveyal/r5) | Reproducible transport studies in R | Departure and arrival matrices, expanded times, accessibility and detailed itineraries | R package and JVM |
| [OpenTripPlanner](https://docs.opentripplanner.org/en/latest/) | Passenger information and transit planning | Multimodal journeys, live updates, service alerts and mobility services | JVM server and [GraphQL](https://docs.opentripplanner.org/en/latest/apis/GTFS-GraphQL-API/) |
| [Peabiru](https://github.com/StrategicProjects/peabiru-routing) | Multimodal research and planning | Matrices, fares, isochrones, facility location and network scenarios | Rust, R, Python, JavaScript and CLI |
| [VIGO](https://github.com/hytangs/vigo) | Local routing, studies and desktop exploration | Journeys, matrices, reach, station paths and optional real-time updates | Rust engine, CLI, HTTP, Python and Studio |
| [MOTIS](https://github.com/motis-project/motis) | Multimodal journey planning with several data standards | GTFS, NeTEx, real-time feeds, geocoding and map tiles | Standalone service with REST and OpenAPI |
| [Valhalla](https://github.com/valhalla/valhalla) | Street routing on tiled OpenStreetMap networks | Directions, time and distance matrices, isochrones and map matching | C++ libraries, command line and HTTP |

Viafold has its own [request model](docs/protocol.md). Existing r5r or
OTP clients need an adapter. Use [the accuracy study](docs/accuracy.md)
to understand disagreements over stop clocks and walks, and the
[measurement guide](docs/measurements.md) to compare CPU, wall time,
peak memory, disk use and results.

## Limits that matter

- Matrices and detailed journeys answer different questions. Verify tight
  deadlines with a detailed search. Strict queries exclude estimated
  events unless you opt in.
- One network has one agency time zone. [Extended clocks](docs/protocol.md#overnight-trips)
  support scheduled service past 24:00 on a single service day.
- Street projections and contours can miss barriers. Inspect walking
  geometry and transfer evidence before relying on a journey.
- The [HTTP service](docs/http.md) is for trusted local programs.
  Keep real inputs and passenger data outside the repository.

## Development

[Architecture](ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) ·
[Working agreements](AGENTS.md) · [Security](SECURITY.md) ·
[Engineering log](CHANGELOG.md)

Viafold adapts selected routing algorithms from Peabiru and journey
types, geography, protobuf readers and test data from VIGO. The
[source map and notices](THIRD_PARTY.md) identify each revision.
See [license status](LICENSE) before distribution.
