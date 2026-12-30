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
