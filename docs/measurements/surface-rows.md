# Verify the cells behind an isochrone

Use the [native surface example](../../examples/measure_surfaces.rs)
to compare every minute value before tracing polygons. Its digest
includes the grid bounds, zoom, labels and all cells in origin,
percentile and grid order. The numbers are little-endian 32-bit
integers. A missing cell contributes `i32::MAX`. The output also
counts finite and zero values across the requested result, including
repeated origins and percentiles.

## Run the synthetic case

Start at the repository root with the pinned Rust toolchain.
Build a graph with the bundled street grid and scheduled transfer.

```sh
. ./scripts/env.sh
cargo build --locked --release --no-default-features --features http --bin viafold
cargo build --locked --release --no-default-features --example measure_surfaces
D=$(mktemp -d)
mkdir "$D/input"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/input"
target/release/viafold build "$D/input" "$D/demo.viafold"
PROBE=target/release/examples/measure_surfaces
"$PROBE" "$D/demo.viafold" < examples/surfaces.json
sed 's/"transit"/"walk"/' examples/surfaces.json | "$PROBE" "$D/demo.viafold"
```

The [request](../../examples/surfaces.json) contains eight points
in longitude, latitude order. The penultimate one has no link and
the last repeats the first. Each pass returns 160 cells at each of
five percentiles per origin, or 6,400 values. Compare counts and
digests with `threads` set to 1, 2, 4 and 8.

| Mode | Finite | Zero | Unreachable |
| --- | ---: | ---: | ---: |
| Transit | 5,150 | 35 | 1,250 |
| Walk | 4,265 | 35 | 2,135 |

A pass asks for the 90th, 10th, 50th, 50th and 75th percentiles.
The example checks sorted output and both occurrences of the median.
It uses a walking speed of 4.5 km/h and a 20-minute walking limit.
Transit adds a two-minute departure window with two draws per
minute on frequency service, seed 91, three rides and a two-hour
trip limit. Set the date and clock for your own service.

The example accepts at most 64 KiB of input. It accepts 1–64
origins, threads and passes. It limits the uncompressed minute
values to 512 MiB. The graph, worker scratch, cell links and
other allocations count separately. The [HTTP service](../protocol.md#reach)
has its own budget and accepts one origin per request.

## Interpret the timers

`load_ms` covers the graph load. The first entry in `times_ms`
includes grid linkage and the first search. Later calls can reuse
links if they fit the graph's cache. Each timer stops before
verifying the grid, checking the counts and hashing the values.
A different answer on a later pass fails the process.

Use [a separate build directory](../measurements.md) for each
revision. For an older revision, copy the example and request
into that checkout before compiling. Use the same graph, compiler
settings and inputs for both binaries. Compare the digests before timing
a larger workload. For the entire process count elapsed time, user
and system CPU, peak RSS and the size of the graph and executable.
Process measurements include answer verification.

## Measure the effect of worker and result storage

On 30 December 2026 compare `980f483` with `fcde555`. Use
the release example from `df39b95` in both trees. The executables
occupy 1,911,136 and 1,889,968 bytes. Use [the same host and
graphs](concurrent-routing.md#workload). Keep the saved revisions
fixed. Neither compilation nor graph preparation contributes to
the numbers below. File loading and cell linkage do.

Take the first eight origins from the [paired workload](paired-itineraries.md#reconstruct-the-same-pairs).
Replace the seventh point with the unlinked `[0, 0]` from the
example and repeat the first origin in the last position. Use the date
and clock of the first pair and zoom 9.
Retain the sampling, labels and limits above. Compare each process
against an additional one-worker run of the earlier executable on
each graph and mode. Include the repeated labels in the digest.

| Graph | Cells per grid | Values per result | Finite on foot | Finite with transit | Zeros per mode |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 53,800 | 2,152,000 | 2,360 | 102,527 | 0 |
| B | 360,472 | 14,418,880 | 2,680 | 1,079,527 | 0 |
| C | 1,065,205 | 42,608,200 | 3,060 | 643,646 | 10 |

Each comparison uses six pairs of fresh processes. Alternate the
launch order, use four workers and run three queries per process.
Each arrow joins two medians. Warm time is the median of the two
queries after the first in each process, then the median across
processes. Percentage changes use the median of the within-pair
ratios. The [single-origin control](#one-origin) uses one worker
and the first origin on each network. Load, first and warm times
are in milliseconds. Peak is the high-water RSS of one process.

| Graph and mode | CPU s | Wall s | Peak MiB | Load ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A walk | 0.721 → 0.685 | 0.250 → 0.237 | 117.3 → 110.2 | 33.4 → 33.5 | 167.0 → 159.0 | 12.4 → 10.4 |
| A transit | 39.037 → 7.980 | 12.672 → 2.376 | 95.1 → 88.3 | 31.1 → 33.2 | 4199.7 → 812.6 | 4123.7 → 720.8 |
| B walk | 3.332 → 3.395 | 1.078 → 1.093 | 387.9 → 336.9 | 121.4 → 127.2 | 765.1 → 782.1 | 23.0 → 18.5 |
| B transit | 82.104 → 15.912 | 23.436 → 5.680 | 380.9 → 329.7 | 123.2 → 112.0 | 8422.8 → 2248.4 | 7384.3 → 1530.2 |
| C walk | 10.171 → 9.490 | 3.067 → 2.836 | 801.2 → 479.9 | 135.4 → 140.0 | 2434.1 → 2262.5 | 69.1 → 50.0 |
| C transit | 82.211 → 19.620 | 24.061 → 7.642 | 707.5 → 471.5 | 129.4 → 135.3 | 9590.9 → 4277.1 | 6922.8 → 1499.5 |

All 216 measured queries agreed with their six references. Together
they covered 4,379,251,920 minute positions. Peak RSS fell in all
36 pairs. With transit the process used 75.8–81.7% less CPU and
67.9–81.5% less elapsed time by the paired measure. All 18 transit
pairs improved on both measures.

On foot, warm times fell by 10.1–27.3%. For the entire walking
process, paired CPU rose by 3.5% on A and 0.1% on B and fell by
2.6% on C. Only two of six pairs on A used less CPU. The medians
in the table can move in the opposite direction from the paired
changes.

### Separate the cost of each change

With only the [shared output rows](../../crates/kernel/src/rows.rs)
from `788261b`, peak RSS fell in all 36 pairs. This run used the
same production code before a test and comment update. On C the walking
process fell from 801.2 to 642.2 MiB. A transit search used **more**
CPU in this experiment. The paired medians rose by 4.0% on A,
3.8% on B and 1.3% on C. Reusing the walking durations only
became possible after separating them from arrival times.

[Storing one grid per rank](../../crates/kernel/src/isochrone/layers.rs)
in `e0c7902` took the walking peak on C from 642.1 to 479.7 MiB
in a separate six-pair check. On B it rose from 324.9 to 336.4 MiB
in all six pairs even though the walking result shrank from 55 to
11 MiB. A smaller output allocation need not lower the peak RSS.

To locate this difference, repeat with diagnostic builds. Sample
resident memory after loading, linking, pricing edges, initializing
the result and starting the workers. Compare the output buffer with
the address range of the temporary sections released by the file
loader. Record only the byte overlap. In three pairs on B the old
55 MiB output reused space in a released 56.5 MiB buffer. The new
11 MiB output had no overlap. With one worker a separate four-pair
check on B changed direction. This reuse depends on the allocator
and the process history. Allocated bytes and resident pages measure
different things.

The [walk table](../../crates/kernel/src/transit/walk/grid/rows.rs)
at `fcde555` adds up to 8 MiB of payload per multi-origin request
to avoid repeating a search from the same stop. A single query
can still run independent searches where the walk limit is short,
a tile clips the stop rectangle or a row exceeds the remaining
byte budget. Compare different networks and origin distributions
before using these numbers to size a service.

### One origin

| Graph and mode | CPU s | Wall s | Peak MiB | Load ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A transit | 4.084 → 4.225 | 4.087 → 4.228 | 72.7 → 70.5 | 24.4 → 24.4 | 1621.8 → 1639.7 | 1225.5 → 1275.3 |
| B transit | 7.860 → 8.056 | 7.867 → 8.065 | 283.2 → 281.8 | 87.2 → 82.2 | 3719.7 → 3667.1 | 2003.7 → 2107.6 |
| C transit | 10.990 → 12.090 | 11.000 → 12.102 | 334.0 → 319.1 | 106.8 → 111.5 | 6981.6 → 7558.2 | 1907.2 → 2184.8 |

The 108 measured queries and three reference queries agreed on
273,703,245 minute positions. On this workload with one origin,
paired CPU rose by 3.5%, 4.0% and 6.8%. Warm time rose by 4.3%,
5.1% and 10.1%. On C every pair used more CPU. The earlier
experiment with shared output rows already shows some of this
cost. No stop table is allocated with one origin. Profile the
individual searches and repeat the comparison before drawing
conclusions about single requests to the HTTP service.

These figures cover minute grids. They exclude polygon extraction,
request admission and response transfer. The service uses one origin
per request and limits the grid to 1,048,576 cells. C exceeds that
limit at the lowest supported zoom.
