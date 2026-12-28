# Measuring cost and accuracy together

Use a release build. Run one child per network and keep it open for
several passes. The [measurement tool](../scripts/measure.py) requires a
POSIX host running macOS or Linux and Python 3.13. It uses only the
standard library. Run from a fresh checkout with uv.

```sh
. ./scripts/env.sh
cargo build --release --locked
D=$(mktemp -d)
mkdir "$D/transfer"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/transfer/"
target/release/viafold build "$D/transfer" "$D/transfer.viafold"
uv run --no-project --python 3.13 scripts/measure.py "$D/transfer.viafold" examples/transfer.ndjson
```

## Compare graph builds

Use [the build comparison](../scripts/compare_builds.py) for changes that
preserve the graph format and contents. Save a release executable from
the previous revision outside the checkout. After building the candidate
with the same compiler, build flags and features, run

```sh
uv run --no-project --python 3.13 python -IB scripts/compare_builds.py \
  "$D/transfer" --baseline "$D/before/viafold" --candidate target/release/viafold
```

Replace `"$D/before/viafold"` with the saved executable. Use the same
input directory for both versions. Each build runs in a fresh process
and writes a new temporary graph. Four pairs alternate order by default.
Choose a different count with `--repeats` and the same access profile
for both versions with `--profile`. A failed build, missing file or
different SHA-256 digest aborts the comparison.

CPU includes user and system time. Wall time includes startup, input,
compilation, graph serialization and shutdown. Hashing and cleanup run
outside the measurement. Peak RSS belongs to each child process. The
report includes each sample and medians without printing file paths
or hashes. Host activity and filesystem caches can affect the results.
The tiny fixture checks correctness. Use a representative network for
resource planning.

### Import results on three extracts

On 28 December 2026 we compared the standalone release CLI before the
street and timetable changes (`c46fa21`) and after (`041660e`). The
host used macOS arm64, ten logical CPUs, 24 GiB and Rust 1.97.1. Four
alternating pairs per row gave the following medians. All eight builds
in each row produced the same graph bytes. The local harness used
the same process boundaries as the script above.

| Network | CPU s before → after | Elapsed s before → after | Peak MiB before → after | Graph MiB |
| --- | ---: | ---: | ---: | ---: |
| A · streets | 2.34 → 2.08 | 2.37 → 2.11 | 422 → 264 | 39.0 |
| A · streets and transit | 3.51 → 3.00 | 3.54 → 3.02 | 565 → 264 | 50.0 |
| B · streets | 3.10 → 2.68 | 3.13 → 2.73 | 551 → 310 | 59.7 |
| B · streets and transit | 10.89 → 7.28 | 10.94 → 7.32 | 1,801 → 754 | 168.3 |
| C · streets | 10.21 → 9.23 | 10.30 → 9.32 | 1,622 → 941 | 167.8 |
| C · streets and transit | 17.55 → 15.08 | 17.62 → 15.20 | 1,902 → 1,059 | 216.0 |

A and B use the private extracts in the [native study](#native-results-on-two-networks).
C is a larger regional extract with a single feed. The street-only
cases omit all schedules. The comparison covers [street compilation](../ARCHITECTURE.md#street-compilation),
[typed rows and streaming table import](../ARCHITECTURE.md#timetable-rows)
together. The native driver below has different setup costs. Use the
figures within each experiment.

## Compare journey matrices with single trips

After building the graph above, use the [deadline workload](../examples/deadlines.ndjson)
to compare the same 18 cells using both interfaces.

```sh
uv run --no-project --python 3.13 scripts/compare_journeys.py "$D/transfer.viafold" examples/deadlines.ndjson
```

Expect 12 trips and six missing cells. The [comparison](../scripts/compare_journeys.py)
checks axis order, all status values, both clocks, duration, walking,
boardings and estimates. It stops on the first differing row. It
recognizes only the documented strict rejection as an estimated-only
cell. Each other search error fails the comparison.

To use another network, replace the example with one
[journey matrix](protocol.md#journey-matrix) request per line. Use
synthetic or public points on the same calendar. Each run starts a new
process including graph loading. The order alternates over three pairs
by default. Set `--repeats` for longer tests. Elapsed time includes
the client and pipes. CPU and peak RSS refer to the engine child only.
The tool keeps one digest per row without printing inputs or paths.
Each method handles different response volumes. Compare times on the
same host and check coverage before drawing conclusions.

### When a matrix can skip a walk

The [access extent](../crates/kernel/src/itinerary/options/clocks/area.rs)
records how far each origin search actually went. It can rule out a
direct walk to a different segment if both ends are outside that area.
A destination inside the area still needs a street search.

These measurements compare `22e8baa` with the extent check enabled on
the same saved graphs. We used one release worker on macOS arm64,
one process per matrix and four alternating pairs per row. The street
and transit inputs are private. The first two networks had projected
schedules and synthetic coordinates. The last two rows used a sample
of public station entrances on the same North American network. See
the [street-only test](../tests/journey_matrix.rs) for a reproducible
correctness check on generated data.

| Workload | Found / cells | CPU s before → after | Elapsed s before → after | Peak MiB before → after |
| --- | ---: | ---: | ---: | ---: |
| Network A, 32 × 32 | 840 / 1,024 | 1.848 → 0.298 | 1.852 → 0.300 | 86.3 → 86.2 |
| A with turns, 20 × 20 | 361 / 400 | 1.116 → 0.431 | 1.120 → 0.434 | 87.6 → 87.4 |
| A, three arrival deadlines | 2,520 / 3,072 | 2.574 → 0.983 | 2.578 → 0.986 | 86.2 → 86.0 |
| Network B, 20 × 20 | 380 / 400 | 1.235 → 0.936 | 1.243 → 0.941 | 318.6 → 318.6 |
| Station entrances, 16 × 16 | 240 / 256 | 0.537 → 0.283 | 0.540 → 0.286 | 343.7 → 343.5 |
| Same entrances, wheelchair profile | 240 / 256 | 0.473 → 0.242 | 0.476 → 0.244 | 341.5 → 341.3 |

The table shows medians including graph load. All output bytes matched.
We allowed 20 minutes per walk, three boardings and 120 minutes in
total. The benefit depends on the distribution of points. In three
additional pairs on A, all 1,024 nearby pairs were reachable and
median CPU changed from 0.261 to 0.245 seconds. With 30 minutes for
the direct walk and 20 for access the check was inapplicable. CPU
was 3.754 and 3.757 seconds on that workload.

## Compare native journeys

The [route driver](../scripts/compare_routes.py) runs two command-line
programs on the same [synthetic requests](../examples/routes.ndjson).
It reports aggregate measurements. It never writes requests or prints
paths, coordinates, trip IDs or response hashes. Use trusted, same-day
workloads and immutable copies of the input data.

### Check a Viafold change

Build the example network at the top of this page. Keep a second release
executable as `BASELINE`. Both programs must read the same graph format.

```sh
uv run --no-project --python 3.13 python -IB scripts/compare_routes.py \
  "$D/transfer.viafold" examples/routes.ndjson --baseline "$BASELINE"
```

The driver compares every response byte, including geometry and timing
evidence. The first changed response fails the run. To test a binary
against itself, set `BASELINE=target/release/viafold`.

### Use a VIGO City

Set `VIGO` to a local [VIGO 1.1.0 executable](https://github.com/hytangs/vigo/releases/tag/v1.1.0).
The two engines need different graph files. Build both from the same
PBF and feed. Keep the executable, City and graphs outside Git.

```sh
VIGO_ROUTING_WALK_SPEED_KPH=3.6 VIGO_ROUTING_TRANSFER_RADIUS_M=1000 \
  RAYON_NUM_THREADS=2 "$VIGO" build --gtfs "$D/transfer/fixture.zip" \
  --osm "$D/transfer/grid.osm.pbf" --street-modes walk \
  --prepare-date 2026-07-15 --output "$D/city"
uv run --no-project --python 3.13 python -IB scripts/compare_routes.py \
  "$D/transfer.viafold" examples/routes.ndjson --vigo "$VIGO" --city "$D/city"
```

Both programs found two journeys in this example. The other two requests
missed the service. In the first trip Viafold reaches the destination
one second after the bus arrives. In the arrival search it starts one
second before boarding. VIGO assigned zero seconds to these walks. The
driver sets zero additional boarding and transfer margins. The regular
[demo](accuracy.md#check-a-scheduled-trip) keeps Viafold's default margin.

Use one request per line with exactly the five fields in the example.
The clock is a whole second on the specified service day. Both programs
can use three boardings, 120 minutes overall and a walking speed of 1 m/s.
Viafold allows estimated events and limits each walk to 20 minutes.
VIGO uses a distance limit of 1.2 km, no departure window and no long
walk extension. These rules can select different stops and vehicles.
A shape count only checks that a line has at least two coordinates.

### Read the result

- `coverage` separates missing and shared journeys. For shared ones
  compare the arrival clock on a departure request or the departure
  clock on an arrival request. A better clock alone cannot validate a path.
- `--repeats` counts fresh process pairs. Their order alternates.
  `--passes` counts complete traversals per child. One pass produces
  no replay statistics. Report the first response including startup,
  the rest of the first pass and all later replies separately. A first
  pass can itself include repeated points.
- CPU is the child process's user and system time. Peak bytes come
  from `wait4`. Elapsed time includes the parent, pipes and response
  checks. The report uses process medians and pooled response latencies.
  One request is in flight at a time. Viafold uses one worker. The
  driver sets two Rayon threads for VIGO.
- `--disable-vigo-cache` turns off VIGO's endpoint and path reuse.
  The service index can stay warm. Both engines must return stable
  results across passes. VIGO's request and timing metadata may vary.

### Native journey results on one network

We ran VIGO 1.1.0 and Viafold `2eca7cd` on network A, on the host used
for the import comparison above. The workloads use synthetic points
and a projected calendar. The request files are private. We used four
alternating process pairs, with endpoint reuse enabled in both engines.

| Workload | Engine | Found per pass | CPU s | Elapsed s | Peak MiB | First reply ms | Later replies p50 / p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 120 new pairs | VIGO | 86 | 0.106 | 0.062 | 231.4 | 22.1 | 0.246 / 0.798 |
| 120 new pairs | Viafold | 97 | 0.361 | 0.369 | 86.4 | 30.8 | 3.114 / 3.914 |
| 72 queries × 5 passes | VIGO | 60 | 0.141 | 0.135 | 231.2 | 22.3 | 0.159 / 0.228 |
| 72 queries × 5 passes | Viafold | 62 | 0.415 | 0.437 | 88.3 | 31.8 | 0.665 / 1.512 |
| 72 queries × 4 clocks | VIGO | 240 | 0.126 | 0.112 | 231.4 | 22.5 | 0.148 / 0.372 |
| 72 queries × 4 clocks | Viafold | 248 | 0.356 | 0.375 | 88.2 | 31.7 | 0.871 / 3.194 |

For the five-pass case the last column uses only passes two through
five. Other rows use the first pass without its initial request. The
four clocks applied offsets of 0, +1, −1 and +60 seconds. Viafold used
less peak memory and returned all the pairs found by VIGO. VIGO used
less CPU and returned results sooner. On the 86 shared new pairs the
median absolute clock gap was 59 seconds, with 13 above five minutes.
On the 60 shared fixed requests it was 169 seconds, with 17 above five
minutes. Disabling VIGO's endpoint and path caches on the repeated
workload raised its CPU time from 0.141 to 0.175 seconds with the
same coverage and clock gaps. The remaining difference warrants
profiling the search itself. Use [the accuracy guide](accuracy.md)
to investigate such gaps.

## Compare one client with four

The [HTTP workload tool](../scripts/measure_http.py) starts its own
loopback server with one worker per client. Keep the graph, inputs
and total number of requests fixed. Use the same `D` as above.

```sh
cat examples/transfer.ndjson examples/deadlines.ndjson > "$D/mixed.ndjson"
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 1 > "$D/serial.json"
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 4 --reference "$D/serial.json"
```

The example sends five requests in a serial reference pass. Eight
warm passes add 40 requests split evenly across clients. A different
workload, changed response, incomplete stream, HTTP failure or query
error stops the comparison. A null result is valid and must stay null.
The two fingerprints cover request lines and ordered response bytes.
Use non-sensitive inputs and keep the reports private.

Use `--passes` to change the total number of warm passes. Choose a
positive multiple of the client count. Each client rotates through
the same lines, reusing its HTTP connection. End-to-end times include
connection setup, reading and decoding on the client. The p50 and
p95 are nearest-rank percentiles across warm requests. CPU, page
faults and peak RSS cover the server's whole lifetime, including
graph loading and the serial reference. Measure steady-state memory
separately. Repeat with the order reversed before comparing timings.
The small fixture tests correctness and has too little work to measure
city-scale throughput.

## Compare native routers

Use this check to isolate routing from Python, R, HTTP and the JVM.
The [executable](../examples/compare_kernels.rs) links Viafold and the
pinned Peabiru core in the same Rust build. Each child process runs
one variant and reads only its own graph. The production library and
packages have no dependency on the reference engine.

Run on Linux or macOS with the `D/transfer` directory from the first
example. The small fixture verifies the setup and includes unreachable
cells.

```sh
cargo build --locked --release --no-default-features --example compare_kernels
uv run --no-project --python 3.13 python -IB scripts/compare_kernels.py "$D/transfer" examples/kernels.json --repeats 3
```

For a larger test, point the [driver](../scripts/compare_kernels.py)
at a read-only directory with one PBF and static GTFS feeds. Keep the
[workload JSON](../examples/kernels.json) outside the input directory.

| Field | Meaning |
| --- | --- |
| `points` | 1–4,096 longitude, latitude pairs. These form both axes of a square matrix. |
| `date` | Service date as an integer in YYYYMMDD form |
| `departures_s` | 1–1,440 independent service clocks in 0–86,399 seconds, preserving repetitions |
| `threads` | 1–64 query workers. Graph construction uses each library's defaults. |

Each clock starts a one-minute window with one frequency draw, seed
1729 and a single median travel time. The limits are three boardings,
120 minutes per trip and 20 minutes per walk at 3.6 km/h. Provision
memory for a full square of results and the larger of the two graph
builds. Compilation occurs before the measurement.

1. The driver builds and saves both graphs in a temporary directory.
   Compare stop and pattern counts, street vertices and edges, saved
   bytes, build time and peak resident memory. Different feed orders
   stop the run.
2. `peabiru` and `viafold` call each native point matrix function
   separately for every departure. `batch` uses the same Viafold
   graph and [retains access work](advanced.md#reuse-a-transit-query-across-departure-times).
   Initial preparation counts toward its first query.
3. The starting variant rotates each round. Each process hashes the
   presence flag and integer minutes of every cell in order. A changed
   value, missing cell, reachability count or shape stops the run.
   No input coordinates, paths or hashes appear in the report.
4. Compare `cpu_s` (user plus system time), `elapsed_s` and `peak_bytes`
   across complete child processes. These include startup, loading,
   hashing and shutdown. Individual call times exclude hashing and
   destruction of the result. `warm_s` and `warm_p95_s` use all calls
   after the first in each process. The p95 is nearest rank. Both are
   null for a single departure.

## Native results on two networks

Measured on 28 December 2026 with Viafold `c46fa21` and Peabiru core
0.1.10, macOS arm64, ten logical CPUs, 24 GiB, Rust 1.97.1 and the
release command above. Each row summarizes six fresh query processes
with two workers. Ten departures per process included seven distinct
clocks and three repeats. Every variant returned identical minutes
and reachability, including the missing cells.

| Network and variant | CPU s | Elapsed s | Peak MiB | Load ms | First ms | Warm p50 / p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A · Peabiru | 1.833 | 1.142 | 991.2 | 137.5 | 99.9 | 97.9 / 104.8 |
| A · Viafold | 1.099 | 0.595 | 92.8 | 20.9 | 89.7 | 52.8 / 58.9 |
| A · Viafold batch | 0.550 | 0.295 | 92.4 | 21.0 | 89.5 | 19.7 / 20.4 |
| B · Peabiru | 4.683 | 2.693 | 2,374.6 | 371.9 | 237.4 | 233.7 / 244.1 |
| B · Viafold | 1.638 | 0.916 | 325.7 | 79.2 | 87.2 | 82.2 / 89.4 |
| B · Viafold batch | 1.544 | 0.850 | 325.0 | 77.7 | 88.0 | 74.3 / 81.0 |

Network A used one feed, 2,900 stops and a synthetic 200 by 200 grid.
It returned 332,344 reachable cells out of 400,000 per process.
Network B included headways, six feeds, 23,213 stops and a 40 by 40
grid. It returned 15,220 of 16,000. Each grid models synthetic demand
on operational street data and projected timetables. The workloads
and feeds are private. The shipped example reproduces the method.

Construction has a separate memory budget. A single build per engine
gave the following figures, with Peabiru built first. Filesystem caches
and other host activity were uncontrolled.

| Network and engine | Build and save CPU s | Peak MiB | Graph MiB |
| --- | ---: | ---: | ---: |
| A · Peabiru | 9.38 | 736 | 320 |
| A · Viafold | 4.53 | 612 | 50 |
| B · Peabiru | 24.51 | 2,202 | 837 |
| B · Viafold | 13.49 | 1,835 | 168 |

These results cover point matrices at a single percentile. Detailed
journeys, other dates and different service policies need independent
[accuracy checks](accuracy.md). The size of one graph says little about
build memory or how much reuse another workload will allow.

## Historical measurements of the first prototype

The initial import included a São Paulo sample. Current tests use
a generated headway feed. The figures below describe the initial build.

On 27 December 2026, macOS arm64, ten logical CPUs, 24 GiB, Rust
1.97.1, release profile, one query thread. Each row represents one
process. The first pass includes launch and network load. The median
uses five warm passes. CPU and maximum resident set size (RSS) cover the
entire child process across six passes. Wall time includes input, response
drain and parsing. CPU excludes the client. Graph construction is separate.

| Fixture | Requests per pass | Graph bytes | First pass ms | Warm median ms | Total CPU ms | Peak RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Synthetic transfer | 3 | 17,256 | 23.07 | 1.82 | 14.35 | 3.83 |
| Bundled São Paulo subset | 2 | 1,357,920 | 16.42 | 3.90 | 24.94 | 8.83 |

The output digest matched across repetitions of each input. These tiny
cases exercise the protocol. They cannot establish city-scale efficiency
or routing parity. Other host activity and filesystem caches were
uncontrolled. CPU time does not measure electrical energy.

## Before replacing a reference engine

1. Record OS, CPU allocation, memory limit, versions, input hashes, feed
   order, calendar coverage and seeds. Use public or synthetic test data
   here. Keep private datasets and application replay outside this repository.
2. Run reference and candidate on the same origin and destination order,
   dates, time zone, access limits, walking speed, transfers, horizon,
   rounding, frequency assumptions and thread counts. Alternate run order.
   Compare **every** cell keyed by departure, origin and destination,
   including missing pairs. Vary thread count and origin chunk size.
3. Test forward and reverse journeys at the boundary, one second earlier
   and one second later. Audit walking access, disconnected streets,
   overnight service, transfer rules, stop and trip identities, arrival
   deadlines, unavailable shapes and uncertain schedules. Distinguish
   an unsupported query from a missing route. Replay entire days in the
   consuming application.
4. Isolate build, cold load, warm throughput and steady state. Compare
   end-to-end p50 and p95, CPU seconds per successful workload, memory
   peak, idle memory, disk, minor and major faults, swap and error counts.
   On Linux use an isolated cgroup for combined peak memory, including
   helpers. Test at least three contrasting networks with one and four
   clients and at least one multi-feed input. Never trade missing results
   for throughput.
5. The proposed adoption target is at least 50% lower CPU and peak RAM on
   equivalent work without worse p95, unexplained coverage losses or
   invalid accepted schedules. It is an engineering target. No production
   claim has been established.
