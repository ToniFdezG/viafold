# Viafold

**One transit graph for matrices and door-to-door journeys.** Viafold is
a private Rust prototype for applications that need both travel-time
profiles and detailed, time-constrained trips. It loads a single network
into one process. No JVM, R installation or separate routing server is
required.

| Operation | Output |
| --- | --- |
| Transit matrix at independent departure times | Streamed rows of integer P50 minutes, including explicit unreachable cells |
| Walking matrix | Street travel times without building a retained hierarchy for each walking speed |
| Depart at a given second | An earliest-arrival candidate with walks, waits, transit IDs and geometry quality |
| Arrive by a given second | A latest-departure candidate checked by forward search |

The routing kernel adapts selected algorithms from Peabiru and journey
types and geographic checks from VIGO. See the
[source map and license notices](THIRD_PARTY.md).

Use the [stream protocol](docs/protocol.md) for a single client or
[local HTTP](docs/http.md) to share a loaded network across programs.

[Install a wheel or the CLI](docs/installation.md) · [Python API](docs/python.md) ·
[Rust example](examples/transfer.rs)

## Try a transfer

Install Rust through [rustup](https://rustup.rs/). The repository pins
Rust 1.97.1. On macOS install Apple's Command Line Tools. From a POSIX
shell in this checkout, run

```sh
./scripts/demo
```

The demo builds a disposable graph from a synthetic grid and two scheduled
bus trips. It feeds [three requests](examples/transfer.ndjson) through the
same process. At 07:55 the first row is `[15,35]` minutes. At 08:00 the
traveler has missed the first bus and the row is `[null,null]`. The detailed
journey reaches the destination at 08:30:01. To arrive by that exact second,
the last feasible departure is 07:58:58 under the model's boarding rule.
The one-second walk at each end matters when checking deadlines.

## Use a local network

Put one OSM PBF and the matching static GTFS ZIP files in an input
directory. Supply service dates and seconds in a single local service clock.
Choose a new output file for every build. The following example builds
a network from the scheduled synthetic feed.

```sh
. ./scripts/env.sh
cargo build --release --locked
mkdir -p data
mkdir -p data/input
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip data/input/
target/release/viafold build data/input data/demo.viafold
target/release/viafold stream data/demo.viafold < examples/transfer.ndjson
```

For embedded use, construct one `viafold::Engine` per network and call
`matrix` or `route` by reference. Generate the Rust API docs with
`cargo doc --locked --no-deps`.

## Read before integrating

This is a candidate engine. It does not implement the r5r R API or OTP
GraphQL, guarantee their answers on arbitrary feeds, or validate an entire
day of activities. The native interface is a Rust library and a local
NDJSON stream. Headway-based estimates require explicit consent for
detailed journeys. Street connectors can be unverified. Keep a reference
system until coverage, timing, transfer and resource checks pass.

- [Protocol and error handling](docs/protocol.md)
- [Architecture and precision limits](ARCHITECTURE.md)
- [Measurements and acceptance criteria](docs/measurements.md)
- [Development and verification](CONTRIBUTING.md)
- [Security](SECURITY.md), [ownership](LICENSE) and [upstream notices](THIRD_PARTY.md)
- [Engineering log](CHANGELOG.md) and [release status](RELEASES.md)
