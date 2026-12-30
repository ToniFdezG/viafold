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
for mode in walk bicycle car
do
    sed "s/transit/$mode/" examples/surfaces.json | "$PROBE" "$D/demo.viafold"
done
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
| Bicycle | 5,600 | 80 | 800 |
| Car | 5,600 | 265 | 800 |

A pass asks for the 90th, 10th, 50th, 50th and 75th percentiles.
The example checks sorted output and both occurrences of the median.
Use 4.5 km/h on foot and a 20-minute trip limit for each street
mode. Cycling uses 12 km/h up to traffic stress level 2. Driving
uses the speeds and turn costs from the graph.
Transit uses a 20-minute walking limit and adds a two-minute departure window with two draws per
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

## Link a cold grid for simultaneous HTTP readers

On 30 December 2026 compare `fcde555` with `3c244cd` using
[the same host, graphs and compiler](concurrent-routing.md#workload).
The release HTTP executables occupy 9,917,472 and 9,941,168 bytes.
Start a fresh process for each run. Alternate order within consecutive
pairs. Use one worker and routing thread per client. Have each
[reach request](../protocol.md#reach) ask for one thread. Use one
persistent loopback connection per reader. Connect before releasing
the first request and synchronize the readers before each wave.

Use [the departure cases](paired-itineraries.md#reconstruct-the-same-pairs)
in input order, including each origin, service date and clock. Take
two cases for one client and eight for eight clients. Assign one
origin per client and advance cyclically by one after each wave.
Set the walk limit to 20 minutes, walking speed to 4.5 km/h, trip
limit to two hours, ride limit to three, seed to 91 and cutoffs
to 10 and 20 minutes.

| Graph | Zoom | Cells per grid |
| --- | ---: | ---: |
| A | 10 | 214,263 |
| B | 9 | 360,472 |

For walking, run six pairs with three more waves after the first.
For transit, run four pairs with two more waves, two draws per
minute in a two-minute window and percentiles 90, 10 and 50 in
that order. Check the [HTTP response](../../scripts/measure_http.py)
against the complete serial `stream` response from the earlier
binary, including the geometry.

CPU, elapsed time and peak resident memory cover the entire server
process, including one health check and shutdown. Start measures
from launch until the listener is ready, including graph loading.
First is the slowest client in the first wave. Warm is the median
of those maxima for the remaining waves. Both include upload,
routing, contour extraction and reading the response. The table
shows medians per revision. Percentages below use the median of
the changes within pairs.

| Graph | Mode | Clients | CPU s | Wall s | Peak MiB | Start ms | First ms | Warm ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | walk | 1 | 1.547 → 1.651 | 1.551 → 1.655 | 95.3 → 95.3 | 26.3 → 29.5 | 1498.5 → 1600.4 | 7.6 → 7.2 |
| A | walk | 8 | 31.439 → 2.478 | 4.225 → 2.127 | 314.0 → 254.0 | 45.4 → 49.0 | 4091.7 → 2020.1 | 24.2 → 16.4 |
| B | walk | 1 | 1.886 → 1.826 | 1.890 → 1.830 | 294.8 → 294.8 | 89.3 → 89.3 | 1757.0 → 1697.0 | 10.4 → 10.7 |
| B | walk | 8 | 34.126 → 2.518 | 4.574 → 1.991 | 680.0 → 539.5 | 117.6 → 134.7 | 4337.5 → 1763.1 | 31.7 → 21.1 |
| A | transit | 1 | 5.569 → 5.325 | 5.579 → 5.331 | 78.0 → 78.0 | 28.9 → 27.5 | 3094.3 → 2841.0 | 1292.9 → 1230.2 |
| A | transit | 8 | 88.288 → 58.009 | 12.472 → 10.124 | 195.6 → 138.7 | 54.9 → 52.8 | 6664.6 → 4410.1 | 2849.2 → 2823.6 |
| B | transit | 1 | 8.059 → 7.669 | 8.069 → 7.676 | 280.6 → 280.9 | 85.9 → 83.7 | 3722.3 → 3655.3 | 2127.5 → 1965.3 |
| B | transit | 8 | 139.931 → 106.747 | 19.172 → 16.692 | 541.8 → 445.7 | 158.4 → 151.5 | 9169.2 → 6715.2 | 4859.5 → 4916.0 |

The 1,296 measured HTTP responses matched the reference. For eight
walking clients, server CPU fell by 92.1% and 92.8%. Peak RSS fell
by 18.5% and 21.2%. All twelve pairs used less CPU and less memory.
With one walking client, CPU rose by 2.1% on A and fell by 0.9% on B.
The one-client case has no overlapping requests to share a new grid.

For eight transit clients the first wave completed 34.4% sooner
on A and 27.2% sooner on B. Server CPU fell by 34.3% and 23.8%,
and peak RSS by 28.5% and 17.7%. All eight pairs used less CPU
and less memory. Later waves still perform independent searches.
On B every warm transit comparison with eight clients took longer,
a median increase of 0.6%. With one client, the transit peak grew
by less than 0.3 MiB in the medians on both graphs.

The [installed reader test](../../scripts/check_readers.py) also
checks variations in departure clock, speed, cutoff and thread
limit across 14 waves of eight clients. Cycle through twelve grid
keys, then request the first one again. Compare every response with
a serial request. All 11,200 replies matched in 100 local runs.
Only the [street projections](../../crates/kernel/src/isochrone/linkage.rs)
are shared. Active readers can keep a displaced grid alive. Include
those arrays and the cost of each search when sizing a service.

## Project street destinations from shared walking labels

Compare `3c244cd` with `0c6af47` on 30 December 2026. Use the
[host and graphs above](concurrent-routing.md#workload). Copy the
[updated example](../../examples/measure_surfaces.rs) into the
earlier checkout to include cycling and driving. The executables
occupy 1,915,328 and 1,939,472 bytes. Use the zoom 9 workload and
[timers](#measure-the-effect-of-worker-and-result-storage).
Alternate release processes within each pair. The arrows show the
median of each version separately. Percentages use median changes
within pairs.

### Eight origins with four workers

Compare all three street modes with six pairs and three passes on
each network. Include the isolated origin and the repeated one.
All 6,568,877,880 positions including the single-thread reference
runs agreed.

| Graph and mode | CPU s | Wall s | Peak MiB | Load ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A walk | 0.456 → 0.419 | 0.158 → 0.141 | 111.0 → 68.9 | 23.3 → 24.2 | 106.1 → 95.8 | 7.0 → 1.3 |
| A bicycle | 0.740 → 0.607 | 0.278 → 0.208 | 111.5 → 70.0 | 44.5 → 39.6 | 163.1 → 131.4 | 21.5 → 5.5 |
| A car | 0.778 → 0.769 | 0.287 → 0.285 | 115.1 → 115.0 | 35.1 → 35.4 | 144.4 → 144.1 | 41.4 → 41.8 |
| B walk | 3.563 → 3.391 | 1.135 → 1.070 | 336.3 → 267.5 | 123.8 → 132.8 | 827.6 → 773.2 | 17.9 → 4.7 |
| B bicycle | 3.007 → 2.899 | 1.004 → 0.932 | 337.9 → 269.4 | 123.7 → 124.5 | 685.3 → 652.4 | 26.7 → 6.3 |
| B car | 3.943 → 4.064 | 1.314 → 1.367 | 347.6 → 347.5 | 117.5 → 126.4 | 783.9 → 804.7 | 144.9 → 147.5 |
| C walk | 9.477 → 9.344 | 2.822 → 2.708 | 479.7 → 306.0 | 133.6 → 133.0 | 2263.2 → 2207.1 | 47.3 → 9.7 |
| C bicycle | 9.168 → 8.460 | 2.809 → 2.493 | 480.2 → 305.9 | 135.6 → 132.4 | 2187.2 → 1985.9 | 63.5 → 9.8 |
| C car | 11.875 → 11.144 | 3.569 → 3.357 | 488.5 → 487.1 | 131.7 → 134.7 | 2514.0 → 2345.5 | 277.8 → 268.1 |

For walking and cycling, peak RSS and warm time fell in all 36
pairs. The median peak fell by 20.3–38.0% and the median warm
time by 73.6–85.1%. The effect on whole-process CPU was smaller,
down 2.0–10.4%. On the first call the engine still projects every
grid cell onto the street network.

Driving retains incoming edges to price turns. On B, driving
took 2.5% more CPU, 2.8% more wall time and 2.5% more warm time.
On C the same measurements fell by 5.0%, 5.2% and 3.0%. The
placement of work in the first request affects total CPU. These
trials do not establish an improvement for driving.

The intermediate walking change at `6d89e2d` reduced warm time by
76.8–81.2% across 18 pairs and lowered the peak in every pair.
At that revision walking CPU rose 1.6% on B and warm driving time
rose 3.4% on A and 3.5% on B. Keep driving in the comparison
when changing the street index.

### One origin and one worker

Keep only the first origin. Use four pairs and three passes per
network for walking and cycling. All 369,869,250 positions,
including the reference grids, agreed.

| Graph and mode | CPU s | Wall s | Peak MiB | Load ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A walk | 0.588 → 0.533 | 0.590 → 0.535 | 86.0 → 66.6 | 31.5 → 30.0 | 534.2 → 497.2 | 8.1 → 0.8 |
| A bicycle | 0.421 → 0.404 | 0.424 → 0.407 | 86.1 → 66.7 | 32.3 → 31.2 | 360.0 → 363.1 | 12.6 → 2.5 |
| B walk | 1.792 → 1.803 | 1.795 → 1.806 | 291.1 → 256.8 | 84.1 → 82.3 | 1673.5 → 1700.2 | 8.9 → 1.2 |
| B bicycle | 1.429 → 1.452 | 1.434 → 1.502 | 291.5 → 257.1 | 75.5 → 79.1 | 1308.8 → 1389.0 | 13.4 → 1.7 |
| C walk | 4.201 → 4.230 | 4.205 → 4.273 | 355.8 → 304.7 | 95.5 → 97.7 | 4023.8 → 4132.6 | 27.8 → 2.6 |
| C bicycle | 3.995 → 3.793 | 4.018 → 3.815 | 356.1 → 304.8 | 95.7 → 97.2 | 3817.6 → 3675.7 | 35.1 → 2.6 |

Warm time fell in all 24 pairs. The median peak fell by 11.7–22.6%.
Two walking pairs had a higher peak. On B and C walking CPU rose
1.4% and 0.8%. Across the same graphs, cycling CPU fell 1.1% and
3.5%. On B one walking process took 3.57 s of wall time for
2.28 s of CPU. The table retains all runs. Check cold cost on
a second host before relying on small differences.
