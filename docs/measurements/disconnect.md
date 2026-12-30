# Release workers after a client disconnects

A caller that leaves before the first row can still occupy a worker.
The worker releases its place when the calculation stops. The
[walking search](../../crates/kernel/src/transit/walk/frontier.rs)
checks for cancellation during a single origin. The [batch test](../../crates/kernel/src/transit/matrix/batch.rs)
also checks linked and unlinked origins, with and without cached
results. A worker that notices cancellation skips the memo.

## Hold every replacement

Compare `e599bae` and `4581cef` on 30 December 2026 on the
[same host and saved graphs](concurrent-routing.md#workload).
Use release builds with HTTP and without file exports. The binaries
are 9,928,496 and 9,929,392 bytes. Neither comparison builds a graph.

Use the [disconnect procedure](../measurements.md#reclaim-every-worker-after-a-disconnect)
on the three [wide walks](matrix-walks.md#repeat-on-a-wider-search).
Run six alternating pairs of fresh processes per setting. Set
`--clients`, `--workers`, `--routing-threads` and `--max-queued` to
the same number. Use a five-second queue wait and a 120-second query
deadline. To reproduce 24 bursts per process, set `--passes` to eight
times the number of workers. Try 2 ms and 8 ms. Record the observed
delay as well as the requested one. The scheduler can resume the
client later.

The original probe used a separate serial stream for its reference.
Verify the three matrices byte for byte both before and after each
group, including the terminal row count. The checked-in driver uses
a serial HTTP pass and accepts a matching reference report. Never
include an abandoned query in the verified response count.

The arrows join medians across the two sets of processes. For each
process use the median of 24 bursts. The last column is the nearest
rank over all 144 bursts per version. Measure from shutdown through
receipt of the first and last replacement permissions. These times
include socket and scheduling costs. The observations cannot tell
how many abandoned queries had already finished.

| Graph | Workers | Delay ms | Actual ms | First ms | Last ms | Last p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 2 | 3.01 → 3.00 | 11.264 → 0.095 | 11.264 → 0.095 | 12.302 → 0.136 |
| B | 1 | 2 | 3.01 → 3.01 | 0.853 → 0.863 | 0.853 → 0.863 | 1.189 → 1.395 |
| C | 1 | 2 | 3.01 → 3.01 | 20.873 → 0.122 | 20.873 → 0.122 | 21.885 → 0.147 |
| A | 8 | 2 | 3.01 → 3.01 | 15.065 → 0.237 | 18.765 → 0.269 | 20.809 → 0.466 |
| B | 8 | 2 | 3.02 → 3.02 | 2.403 → 2.427 | 4.994 → 4.953 | 7.694 → 6.173 |
| C | 8 | 2 | 3.02 → 3.02 | 0.607 → 0.268 | 25.967 → 0.477 | 28.724 → 0.933 |
| A | 8 | 8 | 12.01 → 11.89 | 6.854 → 0.265 | 10.988 → 0.299 | 14.532 → 0.878 |
| B | 8 | 8 | 11.77 → 11.95 | 21.845 → 0.581 | 26.533 → 0.730 | 30.637 → 2.468 |
| C | 8 | 8 | 11.99 → 11.93 | 18.696 → 0.293 | 22.705 → 0.330 | 27.873 → 0.603 |

In 2,592 bursts all 14,688 replacement requests returned the expected
inventory. All 648 complete matrices matched. A later disconnect
helped isolate walking from preparation on B. In a separate instrumented
trial on B with eight workers, timetable selection took 6.95 ms at the
median. Destination linkage took 0.10 ms. With the earlier disconnect
the two builds returned the last place at nearly the same time.
Investigate the work before walking begins.

## Check the cost of each burst

First query measures the first complete matrix after admission on a
new process. Headers measures from sending the first body to receiving
the last HTTP 200 header in a burst. CPU and maximum resident memory
cover launch, loading, two complete serial passes, all disconnected
requests, replacement inventories and shutdown. Percentage changes
are medians of ratios within pairs.

| Graph | Workers | Delay ms | First query ms | Headers ms | CPU s | Peak MiB | CPU change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 2 | 63.4 → 66.3 | 0.112 → 0.092 | 0.728 → 0.470 | 73.1 → 73.2 | -35.3% |
| B | 1 | 2 | 122.4 → 124.5 | 0.097 → 0.100 | 0.881 → 0.895 | 255.9 → 255.9 | +2.0% |
| C | 1 | 2 | 424.5 → 429.6 | 0.113 → 0.097 | 1.569 → 1.087 | 273.3 → 273.4 | -30.9% |
| A | 8 | 2 | 64.5 → 70.3 | 0.411 → 0.380 | 4.238 → 1.093 | 107.2 → 90.5 | -74.2% |
| B | 8 | 2 | 122.7 → 124.2 | 0.424 → 0.425 | 2.150 → 2.154 | 283.4 → 284.0 | -0.1% |
| C | 8 | 2 | 430.6 → 436.9 | 0.478 → 0.416 | 4.687 → 1.728 | 318.2 → 284.4 | -63.1% |
| A | 8 | 8 | 69.9 → 72.1 | 0.405 → 0.410 | 4.322 → 2.696 | 107.2 → 103.7 | -38.2% |
| B | 8 | 8 | 130.5 → 133.4 | 0.449 → 0.438 | 7.510 → 3.172 | 323.6 → 294.8 | -57.6% |
| C | 8 | 8 | 448.1 → 460.0 | 0.459 → 0.449 | 7.147 → 3.322 | 332.6 → 313.5 | -53.3% |

## Keep completed work separate

Use [the wide and mixed checks](point-access.md#send-32-wide-walks-together).
Repeat the 32-client bursts of wide walks with eight workers and 24
waiting places. Also repeat the [six mixed requests](concurrent-routing.md#workload)
with eight clients and no waiting. Use six pairs and 64 warm passes
per process for both checks. All 21,060 replies matched without a
retry. The wide walks cover the largest access areas.

| Graph | CPU s | Peak MiB | Replies/s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 17.533 → 18.360 | 107.1 → 107.8 | 85.1 → 81.8 | 202.97 → 210.76 | 378.55 → 401.94 | 386.25 → 411.98 |
| B | 39.740 → 41.309 | 337.0 → 334.7 | 37.6 → 36.1 | 454.79 → 463.01 | 859.04 → 913.70 | 897.85 → 930.58 |
| C | 32.201 → 33.021 | 328.8 → 331.1 | 46.6 → 46.1 | 379.34 → 379.42 | 713.65 → 728.17 | 762.68 → 758.98 |

| Graph | Start ms | First pass ms | Warm s | CPU | Peak | All p95 | All p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 30.2 → 30.7 | 207.5 → 212.5 | 2.255 → 2.346 | +3.8% | -0.2% | +6.2% | +7.5% |
| B | 103.5 → 100.5 | 395.5 → 400.6 | 5.111 → 5.319 | +1.9% | -0.7% | +1.2% | +0.8% |
| C | 150.4 → 149.2 | 685.2 → 692.9 | 4.117 → 4.165 | +2.7% | +1.0% | +1.7% | -1.2% |

| Graph | Panel | CPU | Peak | Wall | All p95 | All p99 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | mixed | -3.6% | -1.6% | -11.4% | -11.6% | -15.8% | -17.9% | -10.6% | -9.5% |
| B | mixed | +1.2% | +0.3% | +1.0% | 0.0% | +1.1% | +1.6% | +1.1% | +2.6% |
| C | mixed | -0.3% | +0.5% | -0.7% | -0.6% | -4.0% | +0.1% | -1.0% | -4.0% |

For completed wide walks, checking for interruption costs CPU on all
three graphs. With a serial stream, eight pairs of two passes gave
increases of 2.6%, 2.2% and 1.4% across 288 matching matrices.
The 32-client bursts also show higher p95, especially on A. The mixed
results vary by operation. Keep looking for cheaper cancellation and
compare workloads with and without disconnects before sizing a service.

## Stop while selecting the timetable

On 30 December 2026 compare `4581cef` with `2cab58e` on the same
host and graphs. The HTTP binaries occupy 9,929,392 and 9,947,472
bytes. Repeat [the eight-worker test](#hold-every-replacement)
with no deliberate delay and with 2 ms. Each setting still uses
six alternating pairs and 24 bursts per process. Report the first
and last replacement as above. Across all 1,728 bursts, verify
13,824 inventories and the 432 complete matrices before and after
the bursts. All matched the serial stream.

| Graph | Delay ms | Actual ms | First ms | Last ms | Last p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 0.000 → 0.000 | 0.167 → 0.151 | 0.276 → 0.205 | 0.436 → 0.340 |
| B | 0 | 0.000 → 0.000 | 6.432 → 0.165 | 8.658 → 0.196 | 10.436 → 0.261 |
| C | 0 | 0.000 → 0.000 | 1.772 → 0.165 | 2.838 → 0.198 | 3.473 → 0.314 |
| A | 2 | 3.011 → 3.011 | 0.187 → 0.184 | 0.225 → 0.222 | 0.384 → 0.319 |
| B | 2 | 3.016 → 3.015 | 4.073 → 0.317 | 6.024 → 0.388 | 7.168 → 0.660 |
| C | 2 | 3.015 → 3.013 | 0.219 → 0.209 | 0.427 → 0.251 | 0.916 → 0.546 |

| Graph | Delay ms | First query ms | Headers ms | CPU s | Peak MiB | CPU change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 58.1 → 56.7 | 0.386 → 0.363 | 0.468 → 0.442 | 77.8 → 77.8 | -5.1% |
| B | 0 | 127.3 → 128.4 | 0.422 → 0.387 | 2.459 → 0.901 | 283.8 → 259.5 | -62.5% |
| C | 0 | 488.5 → 492.3 | 0.397 → 0.382 | 1.657 → 1.192 | 280.0 → 276.7 | -28.6% |
| A | 2 | 70.0 → 70.9 | 0.391 → 0.376 | 1.090 → 1.106 | 89.5 → 90.0 | -2.0% |
| B | 2 | 140.9 → 144.8 | 0.410 → 0.386 | 2.584 → 1.659 | 284.4 → 277.8 | -36.0% |
| C | 2 | 496.4 → 497.4 | 0.401 → 0.386 | 1.863 → 1.867 | 283.0 → 284.0 | -2.0% |

An immediate disconnect freed all eight places in under 0.4 ms
at p95 on these three graphs. The difference on B is largest before
walking begins. With a 2 ms delay, A already released all workers
quickly. On C the change in overall CPU was small. The measurements
include other work in the process. A check at a pattern or trip
boundary cannot limit the time spent copying a single large table.

### Check completed journeys and matrices

Compare [native journeys](../measurements.md#compare-native-journeys)
using the same two releases. Use 96 requests per graph, half in
each direction, five fresh pairs of processes and four passes per
process. All 5,760 candidate replies matched byte for byte. Found
and neither count the distinct requests on one pass. Wall time,
CPU and peak memory are process medians. First includes loading.
Warm p95 pools the last three passes.

| Graph | Found | Neither | CPU s | Peak MiB | Wall s | First ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 86 | 10 | 0.464 → 0.467 | 75.4 → 75.2 | 0.489 → 0.493 | 34.5 → 35.2 | 1.48 → 1.47 |
| B | 92 | 4 | 2.328 → 2.361 | 256.0 → 256.2 | 2.410 → 2.444 | 111.2 → 113.9 | 8.46 → 8.64 |
| C | 89 | 7 | 0.515 → 0.496 | 270.6 → 270.5 | 0.547 → 0.527 | 125.1 → 119.7 | 1.42 → 1.35 |

Use the [wide walks](#keep-completed-work-separate) for eight
serial pairs of two passes. All 288 matrices matched. The paired CPU
changes were −2.2%, −1.2% and −0.5% for A, B and C respectively.

Repeat the wide bursts with 32 clients. With eight clients use the
four matrix requests on their own, then the six mixed requests.
Keep the same six pairs and 64 warm passes per process. All 30,420
HTTP replies matched, including the serial requests. Absolute times
differ between test sessions. Compare the two releases within each
pair.

| Graph | CPU s | Peak MiB | Replies/s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 26.401 → 25.644 | 109.7 → 110.6 | 56.4 → 59.4 | 311.24 → 287.22 | 586.59 → 555.53 | 608.28 → 564.02 |
| B | 51.713 → 50.564 | 332.0 → 332.0 | 28.7 → 29.9 | 623.34 → 571.46 | 1147.34 → 1090.64 | 1239.28 → 1148.31 |
| C | 38.025 → 37.175 | 333.5 → 331.5 | 40.0 → 40.7 | 439.45 → 430.29 | 819.16 → 829.57 | 920.50 → 866.47 |

| Graph | Start ms | First pass ms | Warm s | CPU | Peak | All p95 | All p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 56.0 → 55.3 | 315.9 → 312.7 | 3.402 → 3.233 | -2.7% | +0.5% | -5.0% | -6.5% |
| B | 157.9 → 156.4 | 486.8 → 488.0 | 6.680 → 6.419 | -2.3% | 0.0% | -5.4% | -6.6% |
| C | 197.1 → 200.2 | 771.2 → 766.1 | 4.799 → 4.717 | -2.3% | -1.1% | +0.5% | -5.1% |

| Graph | Panel | CPU | Peak | Wall | All p95 | All p99 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | matrix | -3.1% | +0.2% | -1.2% | +0.1% | +2.0% | +0.1% | – | – |
| B | matrix | -2.6% | +1.0% | -3.9% | -3.5% | -6.8% | -3.5% | – | – |
| C | matrix | -4.1% | 0.0% | -5.4% | -4.3% | -4.8% | -4.3% | – | – |
| A | mixed | -0.8% | +0.8% | -2.6% | -6.0% | 0.0% | -6.8% | 0.0% | -4.8% |
| B | mixed | 0.0% | -0.7% | +0.9% | +4.8% | +6.8% | +0.4% | +6.1% | +4.9% |
| C | mixed | -2.0% | -0.3% | -3.2% | +3.0% | -1.4% | -5.4% | -4.2% | -3.4% |

Wide bursts used less CPU in all three groups. The mixed result was
less consistent. On B, journey p95 rose in both directions. On C the
combined p95 rose while every operation's p95 fell. A percentile of
pooled requests can select different calls from the percentiles of
the individual operations.

### Repeat a larger p95 with the same build

On B and C run eight groups of four fresh processes with eight
clients, the same six requests and 32 warm passes. Alternate
earlier, later, later, earlier with its reverse. Compare the first
two processes and the last two within each group, always reporting
the change from the earlier build to the later build. For a control
compare each build with itself within each group. Alternate the
direction of the controls too. The same 12,672 verified replies
supply both comparisons. No retries.

Report the median of the relative changes within pairs. A control
shows variation at this concurrency on this host. It cannot
establish an acceptable regression or a confidence interval.

| Graph | Comparison | Pairs | CPU | Peak | Wall | All p95 | All p99 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| B | Change | 16 | -0.70% | -1.46% | -1.08% | +1.20% | -1.40% | -0.15% | -1.69% | +1.95% |
| B | Earlier twice | 8 | -0.44% | +0.04% | -0.99% | +0.19% | -1.59% | -2.33% | -1.59% | -0.06% |
| B | Later twice | 8 | +0.46% | -0.29% | -0.31% | +2.35% | -0.74% | -0.62% | -1.23% | +5.85% |
| C | Change | 16 | -0.83% | +0.08% | +1.42% | +0.83% | +6.34% | -2.96% | +4.81% | +6.34% |
| C | Earlier twice | 8 | -0.82% | +0.46% | -0.52% | -0.95% | -1.72% | +1.48% | -2.85% | -1.72% |
| C | Later twice | 8 | -0.84% | -0.25% | -0.72% | -2.09% | -2.90% | -16.18% | +0.83% | -2.90% |

The initial p95 increases of 4.8% and 3.0% were smaller here.
The higher p99 on B changed direction. On C the higher p99 in the
repeat coincided with higher journey p95 in both directions. The
direction of both journey comparisons on C differed from the
64-pass test. Each operation has fewer observations in this repeat.
Check the full mix on another host and keep its per-operation results
before choosing a production limit.
