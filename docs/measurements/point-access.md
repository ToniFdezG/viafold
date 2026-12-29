# Walking from matrix origins

The [point search](../../ARCHITECTURE.md#walking-from-each-origin)
can get the cost at a stop or a split without listing every visited
vertex. That distinction matters when many searches cover a large
part of the street network at once.

The 30 December 2026 comparison used `ae35f1d` and `e599bae` on the
[same host, graphs and inputs](concurrent-routing.md#workload). Build
with the locked release profile, HTTP enabled and file exports
disabled. The executables occupy 9,928,752 and 9,928,496 bytes.
Use the same saved files. Neither graph construction nor a rebuild
is part of these timings. Arrows join separate medians. Percentages
use the median ratio within alternating pairs of fresh processes.

## Check the time boundary

[Compare the vertex costs](../../crates/kernel/src/transit/walk/access_tests.rs)
with the edge search. Include slopes, forbidden movements, connectors,
missing destinations and both orders of the two initial costs.
Allow a single edge taking 65,534, 65,535 or 65,536 seconds and try
the preceding, exact and next second as the exclusive limit. Check
[tied keys and reuse](../../crates/kernel/src/transit/walk/pending.rs)
against independent stacks sorted by time.

Run the [three native workloads](../measurements.md#compare-native-routers)
on the scheduled and frequency fixtures. Compare the wide example
again with the following substitutions. Take all combinations on
both fixtures and use the same minutes for walking and the trip.

| Setting | Values |
| --- | --- |
| Minutes | 1 · 240 · 1,092 · 1,093 · 20,000 |
| Speed in km/h | 0.0036, 0.1, 3.6, 4.7, 12 |
| Threads | 1, 4, 8 |

Use [the comparison driver](../../examples/compare_kernels.rs) at `db3b487`
on both kernels. The longer limits require direct kernel calls.
All 66,764 percentile positions agreed between independent calls and
batches on both builds. Repeat the [varying chunks](matrix-walks.md#check-larger-walks-and-smaller-chunks)
on the three larger files. The 46,872 positions matched in every
configuration, including 16,740 nulls and 729 zeros.

## Measure bytes during simultaneous walks

Use the [counting allocator procedure](matrix-walks.md#account-for-temporary-memory)
on separate builds. Use one or eight clients, one worker per client,
no auxiliary routing threads and one requested thread per call.
Use the first matrix from the [mixed inputs](concurrent-routing.md#workload),
then the first [longer window and wide walk](matrix-walks.md#repeat-on-a-wider-search).
For each shape release all clients together on the same input,
once for preparation and three more times for measurement. Compare
every response with a serial run of the earlier release.

Subtract live bytes just before each group from the peak during the
group. Take the median of the three differences. The last column
sums requested allocation sizes during a group, including the new
sizes of reallocated buffers. It counts memory requested repeatedly.

| Graph | Clients | Local MiB | Longer window MiB | Wide MiB | Wide allocation traffic MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1.25 → 0.92 | 1.46 → 1.14 | 5.95 → 2.36 | 13.12 → 5.46 |
| A | 8 | 9.72 → 7.25 | 11.49 → 8.90 | 46.84 → 18.34 | 105.02 → 43.74 |
| B | 1 | 7.29 → 7.00 | 9.33 → 9.05 | 14.08 → 9.52 | 36.05 → 25.36 |
| B | 8 | 57.24 → 55.49 | 74.42 → 72.19 | 111.39 → 73.13 | 288.45 → 202.97 |
| C | 1 | 1.65 → 1.37 | 2.17 → 1.85 | 11.46 → 5.40 | 25.15 → 12.98 |
| C | 8 | 12.81 → 10.79 | 17.11 → 14.59 | 89.83 → 41.09 | 201.24 → 103.91 |

For eight wide walks, extra live memory fell by 61%, 34% and 54%.
For local trips on B the decrease was only 3%. The graph and other
matrix work still occupy memory. Measure RSS separately.

## Check CPU and process memory

Use the [wide walks and longer windows](matrix-walks.md#repeat-on-a-wider-search)
with ordinary binaries. Run the three wide requests twice per process
in eight pairs. Run the four windows once per process in six pairs.
Include launch and loading in CPU, wall time and peak RSS. Measure
launch through the inventory and the first matrix separately. All
432 matrices matched.

| Graph | Panel | CPU s | Wall s | Peak MiB | Load ms | First ms | CPU change |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | wide | 0.436 → 0.387 | 0.438 → 0.389 | 75.7 → 72.2 | 23.8 → 24.5 | 70.9 → 63.9 | -11.5% |
| B | wide | 0.835 → 0.777 | 0.838 → 0.781 | 256.8 → 255.1 | 75.9 → 76.3 | 131.3 → 121.1 | -7.1% |
| C | wide | 1.053 → 0.976 | 1.055 → 0.979 | 309.9 → 272.5 | 97.7 → 98.8 | 443.0 → 423.5 | -7.8% |
| A | window | 0.127 → 0.125 | 0.076 → 0.077 | 73.7 → 72.3 | 24.7 → 25.4 | 11.7 → 11.5 | -1.9% |
| B | window | 3.726 → 3.650 | 1.086 → 1.068 | 273.8 → 273.5 | 82.7 → 83.3 | 236.3 → 233.9 | -0.9% |
| C | window | 0.609 → 0.588 | 0.522 → 0.504 | 271.8 → 270.1 | 101.0 → 101.5 | 360.3 → 348.1 | -3.0% |

Wide walks used less CPU on all three files. An earlier trial with
compact labels and the original heap increased CPU. Keeping
pending edges in time order avoids redistributing them between
radix buckets. The short queue requires a machine word per possible
second and space for live entries. Keep the full-width path available
for larger costs.

## Separate matrices and journey durations

Use the [paired HTTP driver](../measurements.md#compare-operations-within-a-workload)
with `--by-operation`, the six [mixed calls](concurrent-routing.md#workload)
and one worker per client. Keep the default routing thread budget.
Do not enable waiting or retries. Run six pairs and 24 warm passes
per process for each graph and client count. All 16,200 responses
agreed, including the first six requests per process. Report process
CPU and peak RSS, then warm wall time and client latency.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 3.019 → 2.990 | 91.9 → 91.3 | 0.621 → 0.614 | 2.16 → 2.04 | 10.03 → 10.18 |
| A | 4 | 3.055 → 3.000 | 96.8 → 97.8 | 0.374 → 0.361 | 5.52 → 5.12 | 24.73 → 24.74 |
| A | 8 | 2.667 → 2.646 | 96.2 → 97.8 | 0.299 → 0.306 | 9.74 → 9.01 | 45.92 → 44.94 |
| B | 1 | 12.979 → 13.074 | 301.5 → 304.6 | 2.419 → 2.434 | 14.61 → 14.53 | 28.97 → 29.81 |
| B | 4 | 15.146 → 15.366 | 318.5 → 316.2 | 1.935 → 1.938 | 44.48 → 45.06 | 85.82 → 90.26 |
| B | 8 | 16.211 → 16.370 | 325.6 → 323.9 | 1.966 → 2.005 | 89.40 → 90.37 | 184.98 → 198.78 |
| C | 1 | 10.575 → 10.371 | 292.1 → 293.2 | 1.962 → 1.884 | 4.86 → 4.62 | 33.61 → 32.80 |
| C | 4 | 9.661 → 9.380 | 295.6 → 296.1 | 1.109 → 1.091 | 10.06 → 9.44 | 81.10 → 79.36 |
| C | 8 | 8.505 → 8.341 | 294.9 → 295.4 | 0.927 → 0.900 | 15.47 → 14.98 | 158.13 → 158.78 |

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 1 | 25.9 → 26.7 | 48.7 → 50.0 | 10.40 → 10.79 |
| A | 4 | 28.7 → 29.4 | 64.8 → 65.5 | 30.23 → 29.48 |
| A | 8 | 28.9 → 29.6 | 76.7 → 76.6 | 52.30 → 53.34 |
| B | 1 | 87.4 → 91.1 | 117.0 → 119.6 | 30.32 → 31.25 |
| B | 4 | 103.8 → 99.8 | 186.5 → 186.0 | 103.55 → 107.46 |
| B | 8 | 116.6 → 114.4 | 245.1 → 239.4 | 219.49 → 234.20 |
| C | 1 | 129.6 → 131.9 | 793.3 → 806.7 | 38.82 → 33.62 |
| C | 4 | 141.1 → 150.3 | 800.3 → 825.6 | 102.48 → 102.72 |
| C | 8 | 144.8 → 146.3 | 823.3 → 828.4 | 184.17 → 183.63 |

The following changes use the ratios within pairs. The ratio of two
separate medians can move in the other direction, as on A at eight
clients. The mixed p95 can also fall on a different operation in each
process. Check each group independently.

| Graph | Clients | CPU | Peak | All p95 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | -2.3% | -0.5% | +0.6% | -7.2% | +3.0% | +0.9% |
| A | 4 | -1.6% | +1.3% | +1.6% | -9.0% | -1.7% | -2.6% |
| A | 8 | +0.1% | -0.3% | +6.1% | -6.0% | +1.4% | -0.8% |
| B | 1 | +0.5% | +0.3% | +3.5% | -1.4% | +3.0% | +1.5% |
| B | 4 | +0.7% | -0.7% | +3.7% | -0.4% | +6.4% | -8.4% |
| B | 8 | +1.7% | -0.1% | +6.9% | 0.0% | +13.9% | +7.0% |
| C | 1 | -1.5% | +0.2% | -3.4% | -12.5% | -9.1% | -6.0% |
| C | 4 | -2.1% | +0.2% | -2.8% | -6.6% | -5.7% | +0.8% |
| C | 8 | -1.1% | -0.1% | -1.3% | -3.5% | +1.3% | -0.3% |

## Repeat with eight clients

[Separate the operations](matrix-clocks.md#isolate-journeys-from-sampled-matrices)
and repeat with eight alternating pairs and 64 warm passes each.
Retain input order in each subset. The matrix panel uses all four
sampled matrices. The journey panel uses both directions of
`journey_durations`. The mixed panel keeps all six original calls. All 37,440 replies matched.

| Graph | Panel | CPU | Peak | Wall | All p95 | All p99 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | matrix | -9.4% | -7.4% | -10.2% | -8.9% | -7.8% | -8.9% | – | – |
| B | matrix | -1.5% | -1.5% | -0.9% | +0.1% | +1.7% | +0.1% | – | – |
| C | matrix | -4.2% | -0.5% | -6.7% | -4.7% | -4.5% | -4.7% | – | – |
| A | journeys | -1.3% | +0.6% | +1.0% | +0.4% | -0.5% | – | -0.8% | -0.7% |
| B | journeys | +0.4% | +0.4% | 0.0% | +2.6% | +2.4% | – | +1.5% | -0.8% |
| C | journeys | +0.8% | +0.3% | +2.3% | +1.8% | +2.9% | – | +0.9% | +2.9% |
| A | mixed | -1.3% | +0.1% | -2.0% | -0.4% | +0.1% | -6.0% | +1.0% | -0.1% |
| B | mixed | -0.1% | -0.3% | -2.0% | +3.1% | +1.9% | -2.0% | +1.9% | -0.9% |
| C | mixed | -2.0% | +0.3% | -0.4% | -1.6% | -1.8% | -4.1% | -1.4% | -1.8% |

In the matrix-only runs CPU and peak RSS fell on all three graphs.
On B, matrix p95 changed by +0.1%. Under mixed load, B still had
a higher p95, up 3.1% after a 6.9% increase in the shorter trial.
The 13.9% increase for departure queries shrank to 1.9% in the
longer mix and 1.5% in the separate journey run. Detailed journeys
use a different street search. These comparisons do not isolate the
cause of their latency changes. A's initial mixed p95 increase did
not repeat. Recheck mixed traffic and each direction on another host.

## Send 32 wide walks together

Keep eight workers and eight routing threads. Use the same three
wide requests, one requested thread per call and six alternating
pairs. In the [comparison driver](../../scripts/compare_http.py)
use the following options.

```text
--clients 32 --workers 8 --routing-threads 8 --synchronize-clients
--max-queued 24 --queue-timeout-ms 10000 --by-operation
--passes 64 --repeats 6
```

All clients send the same request together and wait for every caller
before advancing. Two rounds per client give 192 warm calls in each
process. The first three serial requests also count towards process CPU
and peak RSS. The queue allows a burst beyond the active worker count.

| Graph | CPU s | Peak MiB | Replies/s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 22.598 → 20.033 | 140.5 → 111.1 | 67.8 → 75.5 | 248.87 → 235.27 | 486.19 → 435.22 | 494.75 → 449.99 |
| B | 43.470 → 39.508 | 391.0 → 336.9 | 34.2 → 38.3 | 494.28 → 446.53 | 942.39 → 848.37 | 987.28 → 876.16 |
| C | 33.342 → 29.416 | 389.2 → 331.5 | 45.1 → 52.6 | 384.48 → 329.23 | 729.67 → 647.33 | 772.66 → 661.69 |

| Graph | Start ms | First pass ms | Warm s | CPU | Peak | All p95 | All p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 36.7 → 36.4 | 249.2 → 226.3 | 2.833 → 2.544 | -10.3% | -20.7% | -10.8% | -9.4% |
| B | 107.8 → 105.0 | 420.0 → 381.8 | 5.615 → 5.016 | -8.7% | -14.8% | -9.8% | -11.6% |
| C | 131.7 → 134.9 | 686.8 → 645.2 | 4.259 → 3.650 | -11.1% | -15.2% | -10.6% | -15.5% |

All 7,020 responses matched without retries. The changes within
pairs range from 8.7% to 11.1% less CPU, 14.8% to 20.7% less peak
RSS and 9.8% to 10.8% lower p95. This measures simultaneous
matrix requests with a queue. With a changing mix of requests,
the worker count, arrival rate and operations also affect tail
latency. Keep the two workloads separate.
