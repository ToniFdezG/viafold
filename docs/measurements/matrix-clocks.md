# Sharing scheduled departures across matrix readers

The [unpriced matrix](../../ARCHITECTURE.md#arrival-and-departure-storage)
borrows clocks from the pinned timetable. Vehicles can change order
between stops. Searching every run at those stops put a measurable
cost on the first attempt to save memory. The [departure index](../../crates/kernel/src/transit/raptor/order.rs)
addresses that extra work. Fare searches keep their own stop table.

The comparison below uses the [same host, three saved graphs and mixed workload](concurrent-routing.md#workload)
on 29 December 2026. Compare `7af61c2` with `47627fb` unless stated
otherwise. The HTTP release binaries without file exports occupied
9,563,056 and 9,623,344 bytes. The graph format and files did not change.
The median of the percentage changes **within pairs** can differ
from a percentage calculated from two separate medians.

## Check boarding decisions

Run the [scan tests](../../crates/kernel/src/transit/raptor/scheduled/tests.rs)
on a three-stop pattern. Keep inactive trips between active ones,
give two trips equal first departures and distinct arrivals and
permute storage order. Check the preceding, exact and following
seconds against an independent enumeration. Verify the alighting
time with and without saved paths, including a change of boarding stop
on the same run when the walk is shorter.

The [publication test](../../tests/support/live.rs) suspends four
matrix readers just after row one. Each requests three identical
origins, two destinations and the same departure twice. A chunk
fits one row. Replace the delay snapshot with a cancellation while
the four readers are suspended. Complete four new requests, release
the original readers and check one last call. All six rows for each
earlier reader must contain 15 and 37 minutes. Every later reader
must get two nulls in every row. Repeated 32 times on the same host.

[Enumerate four-trip columns](../../crates/kernel/src/transit/raptor/order/tests.rs)
over five possible seconds, including ties, negative values and the
unreachable sentinel. Compare every order with an independent search
on both sides of each boarding threshold. Only a strictly later
departure qualifies. Changing the service mask must leave the original
rank usable by a reader that started earlier. Eight readers requesting
one column should read four clocks in total. Check the same answer
when no index fits. In [one complete round](../../crates/kernel/src/transit/raptor/scheduled/tests.rs)
eight readers alternate service and route masks over 192 requests
while an earlier reader keeps its vehicle.

## Why the first version cost more CPU

The first change, `2d3343a`, retained four bytes per active trip
in the selection. It followed that index to the original clocks
for every boarding check. Run [the allocator profile](matrix-walks.md#account-for-temporary-memory)
once, then [the ordinary releases](matrix-walks.md#compare-the-ordinary-binaries)
with six alternating pairs. All 16,200 responses agreed. At eight
clients, the temporary matrix peak above live allocations after the
last group fell by 41–67%. CPU rose on every graph.

| Graph | Extra live MiB | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 22.62 → 7.50 | 3.820 → 3.989 | 108.4 → 93.6 | 0.434 → 0.484 | 13.55 → 14.49 | 64.49 → 64.06 |
| B | 87.11 → 51.63 | 20.166 → 21.021 | 346.4 → 323.0 | 2.557 → 2.704 | 109.88 → 118.11 | 255.00 → 242.59 |
| C | 24.77 → 10.88 | 10.506 → 10.675 | 306.1 → 294.2 | 1.178 → 1.179 | 18.76 → 20.39 | 212.19 → 211.11 |

Repeat [the two wider workloads](matrix-walks.md#repeat-on-a-wider-search)
with four pairs per group. Include startup and inventory in process
CPU and wall time. Compare all rows before accepting each observation.

| Graph | Workload | CPU s | Wall s | Peak MiB | Load ms | First ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A | wide | 0.252 → 0.261 | 0.254 → 0.263 | 77.0 → 75.0 | 26.6 → 27.7 | 76.0 → 78.9 |
| B | wide | 0.533 → 0.545 | 0.535 → 0.547 | 258.1 → 252.5 | 87.9 → 89.8 | 150.5 → 151.8 |
| C | wide | 0.863 → 0.866 | 0.865 → 0.868 | 291.5 → 289.3 | 108.4 → 110.9 | 510.6 → 509.8 |
| A | window | 0.154 → 0.168 | 0.094 → 0.097 | 75.6 → 73.0 | 30.3 → 31.0 | 13.9 → 14.8 |
| B | window | 6.617 → 7.332 | 1.934 → 2.126 | 276.6 → 269.4 | 153.4 → 157.0 | 403.3 → 460.4 |
| C | window | 0.681 → 0.679 | 0.592 → 0.582 | 272.4 → 270.3 | 120.3 → 119.8 | 406.8 → 396.7 |

All 168 replies agreed. CPU for the longer window rose by 9.8% and
9.4% on A and B and fell by 0.5% on C.

Repeat the first long window in a separate diagnostic build. Count
a departure check each time the search inspects a run in a pattern
where two or more vehicles can change order. The original scan
checks **every** selected run when the pattern has such a pair,
even if the departures at this particular stop are in order.
Exclude through services, fare searches and frequency draws
from these counters. Do not time the instrumented build.

| Graph | Active patterns with overtaking | Calls on these patterns | Boarding searches on them | Departures checked |
| --- | ---: | ---: | ---: | ---: |
| A | 3 | 13,560 | 3,504 | 461,244 |
| B | 199 | 337,488 | 539,870 | 28,578,621 |
| C | 3 | 3,849 | 1,214 | 43,810 |

One alternative borrowed the arrival and departure slices separately.
Another stored one reference to the clock pair per vehicle. A third
checked the departure order on the first boarding of each pattern.
Each retained the full scan for overtaking vehicles. In four more
alternating pairs on A and B, the long window cost at least 6.3%
more CPU in all six groups. Saving space alone left the extra
work on this path.

## Measure the shared index

At `47627fb` the selection keeps one slice per active trip, 16 bytes
on this host. A pattern can use a sorted column at any stop if two
vehicles change order. The first request at each such stop sorts
departures and original ranks. Only the affected patterns need
that space. Ordered patterns search directly in the dated selection.

Repeat the HTTP comparison against `7af61c2`. Start one server per
observation with one, four or eight clients and the default routing
thread budget. Run the initial six requests once and the warm requests
24 times, in six alternating pairs per graph and client count.
Check each response against the serial results. Report server CPU
and peak RSS over the whole process. Measure startup to the listening
message and the first six separately. All 16,200 responses agreed.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 4.698 → 4.717 | 92.5 → 92.4 | 1.077 → 0.992 | 4.11 → 3.45 | 16.93 → 16.15 |
| A | 4 | 4.581 → 4.575 | 99.2 → 93.2 | 0.663 → 0.647 | 9.89 → 9.37 | 46.83 → 51.86 |
| A | 8 | 3.542 → 3.514 | 106.8 → 95.3 | 0.450 → 0.456 | 14.36 → 14.17 | 64.10 → 63.92 |
| B | 1 | 19.973 → 20.339 | 306.0 → 306.7 | 5.435 → 5.957 | 33.71 → 35.47 | 68.04 → 78.00 |
| B | 4 | 17.643 → 17.013 | 322.9 → 318.9 | 2.270 → 2.195 | 50.74 → 48.21 | 107.54 → 103.36 |
| B | 8 | 18.460 → 18.016 | 344.0 → 328.5 | 2.413 → 2.354 | 108.12 → 103.61 | 232.21 → 221.41 |
| C | 1 | 10.849 → 11.171 | 294.6 → 293.7 | 2.031 → 2.043 | 5.60 → 5.18 | 34.91 → 36.01 |
| C | 4 | 10.667 → 10.596 | 304.0 → 295.7 | 1.249 → 1.207 | 11.89 → 10.77 | 90.38 → 89.77 |
| C | 8 | 8.937 → 9.242 | 306.7 → 295.7 | 0.977 → 1.020 | 16.79 → 16.40 | 169.19 → 175.01 |

| Graph | Clients | Start ms | First six ms | Warm p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 1 | 44.3 → 46.6 | 77.3 → 78.2 | 21.85 → 19.14 |
| A | 4 | 49.0 → 51.1 | 115.4 → 119.6 | 64.77 → 60.09 |
| A | 8 | 42.5 → 43.8 | 118.2 → 119.1 | 77.07 → 81.29 |
| B | 1 | 130.6 → 153.4 | 169.3 → 206.5 | 79.68 → 89.53 |
| B | 4 | 127.4 → 128.1 | 222.7 → 220.9 | 121.87 → 119.16 |
| B | 8 | 128.8 → 129.4 | 272.0 → 293.3 | 274.20 → 295.83 |
| C | 1 | 155.4 → 155.6 | 857.0 → 831.5 | 36.32 → 37.34 |
| C | 4 | 170.3 → 177.8 | 913.7 → 923.1 | 123.90 → 117.23 |
| C | 8 | 165.0 → 169.6 | 865.2 → 899.5 | 193.59 → 203.23 |

At eight clients paired peak RSS fell by 10.1%, 4.4% and 3.1%.
CPU changed by −1.2%, −5.2% and +2.7%, and warm p95 by −4.0%,
−8.2% and +5.0%. The largest one-client increase in p95 was
6.0% on B. Peak RSS there rose by 0.2%.

## Separate the operations

In the same run, group the warm latency samples by operation and
direction. Compute the nearest-rank percentiles inside each process
before pairing results. Four requests in each pass compute sampled
minutes. The remaining two compute durations in seconds, one for
departures and one for arrival deadlines. Those two use the journey
search. They compete for resources with the matrices.

| Graph | Clients | Matrix p95 | Matrix p99 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 1 | −17.7% | −26.4% | −16.0% | −6.4% |
| A | 4 | −8.8% | +7.2% | −16.1% | −3.0% |
| A | 8 | −5.2% | +26.9% | −0.8% | −0.7% |
| B | 1 | +8.1% | +8.8% | +11.2% | +5.1% |
| B | 4 | −5.6% | −11.3% | −4.1% | −3.0% |
| B | 8 | −2.3% | −11.5% | +5.4% | −2.1% |
| C | 1 | −10.0% | −13.2% | +2.4% | +2.7% |
| C | 4 | −4.4% | −5.8% | −2.8% | −2.0% |
| C | 8 | +1.1% | +1.5% | +4.4% | +4.5% |

There are only 96 matrix observations per process. Their p99 is
the maximum. Each direction has 24 observations per process.

## Repeat the tail measurements

Repeat only the groups where the initial increases warranted more
samples. Use 256 passes per process on A, with eight alternating
pairs. On B use 96 passes in six pairs per client count. On C use 96
passes in eight pairs. The two builds still alternate within each
group. These are separate runs with different host load. Compare
within a pair. The first six serial responses in each process are
included in the agreement count and excluded from warm latencies.

Every one of 47,952 responses agreed. The first table shows medians,
the second gives paired changes alongside the start and first call
group. Split the operations as above in the third table.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 8 | 28.491 → 27.960 | 111.1 → 100.1 | 3.245 → 3.117 | 10.75 → 10.25 | 48.71 → 47.32 | 55.87 → 54.49 |
| B | 1 | 48.170 → 48.286 | 306.1 → 307.2 | 9.610 → 9.336 | 14.46 → 13.95 | 28.51 → 28.91 | 30.66 → 30.75 |
| B | 8 | 58.462 → 56.797 | 345.7 → 332.1 | 6.915 → 6.766 | 85.04 → 81.71 | 175.60 → 174.08 | 201.43 → 197.78 |
| C | 8 | 30.548 → 30.920 | 308.0 → 297.2 | 3.442 → 3.472 | 16.22 → 15.79 | 156.51 → 158.36 | 175.88 → 179.72 |

| Graph | Clients | Start ms | First six ms | CPU | Peak RSS | p95 | p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 8 | 27.6 → 28.3 | 78.8 → 80.2 | −2.3% | −9.8% | −3.3% | −1.6% |
| B | 1 | 86.4 → 88.2 | 119.2 → 119.6 | +0.3% | −0.1% | +1.4% | −0.1% |
| B | 8 | 88.7 → 92.8 | 217.0 → 217.7 | −3.1% | −4.0% | −2.5% | −0.7% |
| C | 8 | 116.2 → 121.4 | 760.7 → 798.4 | +1.5% | −3.8% | +3.4% | +3.0% |

| Graph | Clients | Matrix p95 | Matrix p99 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 8 | −4.1% | −7.6% | −0.8% | −0.9% |
| B | 1 | −4.3% | −3.8% | −0.5% | +1.7% |
| B | 8 | −3.3% | −3.3% | −0.4% | −3.3% |
| C | 8 | −0.9% | −2.9% | +0.6% | +2.9% |

On A, 1,024 matrix observations per process put p99 below the
control. On B, the one-client p95 gap narrowed to 1.4%. In all
three eight-client groups, matrices used less time at p95 and
p99. On C the longer run still showed a 3.4% increase in overall
p95, with higher p95 in both directions of the detailed search.
That search does not use this index. The comparison measures how
the two kinds of requests share the same server. It cannot
establish the cause of the slowdown.

## Send more requests than workers

Fix both workers and total routing threads at eight. Allow eight
waiting uploads with a one-second queue timeout. Use the same mix
with 16 and 32 clients. Run 64 passes per process and four pairs
per group. Allow up to 100 retries per request after an explicit
[busy response](../http.md#absorb-a-short-burst). Include the delay
and the retries in latency. Count the busy responses across every
warm pass for each build. These totals include multiple attempts for
the same work. Use a smaller retry budget in an application with a
short deadline.

All 18,720 responses agreed, including the serial requests.
A busy response is counted separately and cannot replace a result.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 16 | 7.246 → 7.241 | 110.1 → 96.4 | 0.947 → 0.929 | 28.37 → 28.38 | 68.41 → 72.58 | 83.27 → 86.31 |
| A | 32 | 7.292 → 7.173 | 106.9 → 95.2 | 0.950 → 0.934 | 31.00 → 30.12 | 81.50 → 83.44 | 512.58 → 505.75 |
| B | 16 | 36.639 → 35.522 | 343.4 → 320.0 | 4.614 → 4.506 | 181.30 → 173.68 | 265.81 → 256.89 | 295.11 → 289.66 |
| B | 32 | 37.186 → 36.073 | 348.1 → 323.6 | 4.856 → 4.716 | 181.10 → 175.40 | 311.68 → 321.07 | 2539.09 → 2523.35 |
| C | 16 | 18.733 → 18.311 | 303.1 → 292.2 | 2.292 → 2.250 | 67.73 → 62.85 | 202.87 → 208.49 | 255.92 → 258.27 |
| C | 32 | 18.822 → 18.684 | 301.7 → 292.1 | 2.363 → 2.377 | 72.98 → 72.02 | 240.58 → 287.37 | 1182.28 → 1191.84 |

| Graph | Clients | Start ms | First six ms | Busy | CPU | Peak RSS | p95 | p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 16 | 31.3 → 28.9 | 122.8 → 115.1 | 0 → 0 | +3.2% | −11.6% | +5.0% | −1.7% |
| A | 32 | 29.0 → 29.5 | 115.3 → 115.8 | 896 → 907 | −0.9% | −10.9% | +2.7% | +0.4% |
| B | 16 | 95.5 → 92.2 | 334.9 → 331.5 | 0 → 0 | −3.6% | −7.5% | −3.3% | −2.1% |
| B | 32 | 84.4 → 84.8 | 327.0 → 322.2 | 3,169 → 3,047 | −2.8% | −7.3% | +3.0% | −0.7% |
| C | 16 | 128.0 → 127.0 | 829.0 → 823.9 | 0 → 0 | −2.4% | −3.5% | +2.9% | +3.7% |
| C | 32 | 121.7 → 113.0 | 820.2 → 819.2 | 1,576 → 1,698 | −0.5% | −3.4% | +19.6% | +2.5% |

| Graph | Clients | Matrix p95 | Matrix p99 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 16 | −2.3% | +3.0% | +0.6% | +8.6% |
| A | 32 | −26.5% | +0.0% | −0.2% | +1.1% |
| B | 16 | +0.7% | +3.5% | −2.1% | +3.4% |
| B | 32 | −71.6% | −5.8% | +19.2% | +71.5% |
| C | 16 | +6.8% | +5.8% | +8.6% | +3.7% |
| C | 32 | −9.5% | −1.6% | −0.9% | +17.2% |

No request needed a retry with 16 clients. With 32 clients, the
two builds returned 5,641 and 5,652 busy responses across the three
graphs. On B, busy responses to matrices fell from 2,444 to 1,956
while those for arrival deadlines rose from 391 to 563. For the
deadlines, median p95 moved from 247 to 391 ms. There are only
64 samples per direction per process. Changes in which requests
hit the retry delay can move these percentiles substantially.

At 32 clients, peak RSS fell in all three groups. Overall p95 rose
in each group, by up to 19.6% on C. At this load the queue and
retry policy need separate measurements. The absence of differences
in completed replies does not imply a latency guarantee.

## Change the service date under load

Take each of the four sampled matrices twice in succession. First
keep the original weekday across all eight requests. Then change
the second of each pair to the next Sunday. Use eight clients,
16 warm passes and four alternating pairs for each case. The Sunday
result differed from its weekday counterpart in 196, 204 and 215 of
256 positions. All 6,528 HTTP replies agreed between builds.

| Graph | Service | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A | Weekday | 1.207 → 1.152 | 104.4 → 87.3 | 0.139 → 0.128 | 7.45 → 6.82 | 12.43 → 11.54 |
| B | Weekday | 12.774 → 12.824 | 358.2 → 328.5 | 1.562 → 1.555 | 87.88 → 85.35 | 112.12 → 122.14 |
| C | Weekday | 2.415 → 2.420 | 296.7 → 282.7 | 0.226 → 0.224 | 12.61 → 12.57 | 17.07 → 16.47 |
| A | Alternating | 1.685 → 1.675 | 102.7 → 87.7 | 0.199 → 0.196 | 11.13 → 11.33 | 14.91 → 15.35 |
| B | Alternating | 11.635 → 11.601 | 353.3 → 336.7 | 1.464 → 1.438 | 73.22 → 75.52 | 122.62 → 119.21 |
| C | Alternating | 2.334 → 2.369 | 295.9 → 282.3 | 0.215 → 0.215 | 12.30 → 12.03 | 17.38 → 16.98 |

On alternating dates the paired peak fell by 14.7%, 4.7% and 4.5%.
CPU changed by +2.5%, −0.2% and +1.2%. On a fixed date, latency
at p95 on B rose by 9.2%. The graph can keep one active service
mask. Changing masks can cause more work, even though readers of
the earlier timetable keep the choices they need.

## Change the walk, the window and the thread count

Repeat [the wider searches](matrix-walks.md#repeat-on-a-wider-search)
with six alternating pairs. All 252 replies agreed. For the wide
walks paired CPU changed by +5.1%, −2.3% and −1.2%. For the longer
window the changes were +2.9%, −0.6% and +1.8%. Run that window a
second time in every process in a separate six-pair check. All
288 replies agreed. Paired CPU changed by +2.3%, −0.3% and +0.5%.
Peak RSS fell across these checks.

Repeat the [chunk and thread comparison](matrix-walks.md#check-larger-walks-and-smaller-chunks).
Each of the three configurations agreed with the control in every
one of 46,872 positions. These included 16,740 unreachable values
and 729 zeros.

## Check temporary and retained allocations separately

Repeat [the allocation profile](matrix-walks.md#account-for-temporary-memory)
once per build and configuration. Read all columns in MiB.
Extra allocations are measured above live bytes at the end of the
last group. These are separate runs with instrumentation. Timings
come from the earlier uninstrumented comparison.

### Eight readers

| Graph | Live at load | Live at idle | Extra routes | Extra matrix | RSS at load | RSS at idle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 48.16 → 48.16 | 50.58 → 50.70 | 4.93 → 5.70 | 22.62 → 9.76 | 68.84 → 68.95 | 107.77 → 90.64 |
| B | 161.64 → 161.64 | 168.76 → 171.13 | 7.93 → 8.25 | 87.11 → 57.98 | 245.69 → 243.48 | 300.53 → 268.89 |
| C | 198.59 → 198.59 | 203.37 → 203.44 | 4.64 → 4.66 | 24.77 → 12.14 | 266.31 → 266.08 | 302.72 → 287.91 |

### One reader

| Graph | Live at load | Live at idle | Extra routes | Extra matrix | RSS at load | RSS at idle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 48.16 → 48.16 | 50.58 → 50.70 | 0.75 → 0.75 | 2.87 → 1.25 | 68.72 → 68.80 | 80.69 → 78.44 |
| B | 161.64 → 161.64 | 168.76 → 171.13 | 1.40 → 1.40 | 10.91 → 7.29 | 243.61 → 243.59 | 268.08 → 265.09 |
| C | 198.59 → 198.59 | 203.37 → 203.44 | 0.68 → 0.68 | 3.10 → 1.65 | 266.45 → 266.12 | 277.33 → 275.95 |

With eight readers the extra live peak during a matrix fell by
57%, 33% and 51%. At idle the live allocations grew by 0.12, 2.37
and 0.07 MiB. On B this is consistent with the number of patterns
for which the graph can retain a lookup. Process RSS after idle
fell on each graph. One observation cannot establish an upper
bound on resident memory over the life of the service.

## Check a full run through the Python client

Run [the installed-client workload](python-readers.md#how-to-reproduce-the-workload)
once per graph with the wheel from `47627fb`. The executable with
file exports occupied 8,516,464 bytes. Check 147,456 full journeys,
1,536 complete matrices, 1,536 partial reads, 1,536 rejected requests
and three post-idle journeys. All checks passed. Each of the 48
samples had nine server threads and at most nine TCP descriptors.
One listener and one thread remained after the pause.

| Graph | Loaded MiB | Peak MiB | Pool closed MiB | After 12 s MiB | CPU s | Wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 68.67 | 112.80 | 112.77 | 112.56 | 101.613 | 18.817 | 1.984 | 7.865 |
| B | 243.67 | 324.77 | 280.31 | 280.11 | 454.657 | 69.351 | 8.740 | 19.873 |
| C | 266.50 | 296.92 | 247.23 | 247.03 | 116.260 | 22.741 | 2.511 | 7.509 |

After the pause, RSS was 43.89 and 36.44 MiB above startup on A
and B. On C resident memory fell during the last few rounds.
RSS ended 19.47 MiB below the initial sample. These single runs
exercise cancellation, connection reuse and resource release. Use
the paired runs above to compare performance.

## Isolate journeys from sampled matrices

Repeat the [longer measurement](#repeat-the-tail-measurements) on
29 December 2026 using `7af61c2` and `47627fb`. Use the same host,
files, six requests, client rotation and default routing budget.
Keep eight clients and eight workers throughout. Filter the original
workload without changing any coordinates, clocks, limits or request
order. Use six alternating pairs of fresh processes and 96 warm passes
per process for each graph and workload. Pass
[`--by-operation`](../measurements.md#compare-operations-within-a-workload)
to the comparison driver.

| Calls | Requests per pass | What each client repeats |
| --- | ---: | --- |
| Depart | 1 | The departure-time journey durations |
| Arrive | 1 | The arrival-deadline journey durations |
| Both | 2 | Both sets of durations in the original order |
| Matrix | 4 | All four sampled matrices |
| Mixed | 6 | All six original requests |

All 48,888 replies agreed, including the first pass in each process.
No retries were needed. The first table shows medians per build.
CPU and peak RSS include startup and the first pass. Warm elapsed
time and latency exclude both. The second table reports median
changes within pairs.

| Graph | Calls | CPU s | Peak MiB | Warm s | p95 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| A | Depart | 1.953 → 1.935 | 93.0 → 91.2 | 0.227 → 0.219 | 24.51 → 23.62 |
| A | Arrive | 0.558 → 0.573 | 75.2 → 74.9 | 0.064 → 0.064 | 7.58 → 7.78 |
| A | Both | 6.809 → 6.787 | 94.6 → 94.6 | 0.808 → 0.783 | 53.65 → 51.67 |
| A | Matrix | 4.328 → 4.140 | 105.8 → 89.1 | 0.508 → 0.479 | 13.48 → 13.38 |
| A | Mixed | 11.850 → 11.755 | 110.8 → 99.5 | 1.326 → 1.299 | 54.56 → 54.67 |
| B | Depart | 12.316 → 12.359 | 305.1 → 305.2 | 1.489 → 1.466 | 146.21 → 143.96 |
| B | Arrive | 6.985 → 6.979 | 262.6 → 262.4 | 0.836 → 0.829 | 81.02 → 80.43 |
| B | Both | 24.648 → 24.486 | 300.3 → 299.9 | 2.902 → 2.893 | 178.74 → 178.05 |
| B | Matrix | 32.522 → 30.975 | 358.9 → 327.8 | 3.955 → 3.706 | 98.89 → 91.02 |
| B | Mixed | 60.575 → 58.980 | 341.1 → 324.0 | 7.170 → 7.064 | 183.44 → 181.51 |
| C | Depart | 7.980 → 7.993 | 299.7 → 299.5 | 0.816 → 0.811 | 77.46 → 74.93 |
| C | Arrive | 12.029 → 11.989 | 287.7 → 286.8 | 1.397 → 1.383 | 130.64 → 130.60 |
| C | Both | 24.949 → 24.856 | 295.3 → 294.5 | 2.842 → 2.817 | 175.07 → 174.60 |
| C | Matrix | 5.649 → 5.433 | 297.1 → 282.8 | 0.627 → 0.601 | 16.52 → 16.18 |
| C | Mixed | 31.876 → 31.837 | 307.9 → 299.2 | 3.665 → 3.578 | 165.76 → 169.59 |

| Graph | Calls | CPU | Peak RSS | Warm time | p50 | p95 | p99 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Depart | −0.4% | −1.5% | −3.5% | +0.3% | −4.2% | −10.2% |
| A | Arrive | +1.6% | −0.3% | −0.2% | +3.1% | +3.5% | +2.0% |
| A | Both | −1.5% | −0.4% | −2.4% | −2.7% | −1.2% | −3.0% |
| A | Matrix | −4.5% | −16.0% | −3.8% | −4.9% | −0.3% | +5.7% |
| A | Mixed | −0.9% | −10.1% | −3.1% | −4.4% | −1.5% | −1.4% |
| B | Depart | +0.3% | +0.4% | −2.0% | +1.5% | −1.0% | −2.2% |
| B | Arrive | +0.1% | −0.2% | −1.1% | +1.1% | +1.5% | −1.7% |
| B | Both | −0.4% | −0.6% | −0.2% | +0.7% | −0.1% | +0.3% |
| B | Matrix | −4.8% | −8.6% | −6.7% | −5.0% | −6.9% | −6.8% |
| B | Mixed | −3.2% | −4.9% | −1.2% | −4.4% | +0.1% | +0.9% |
| C | Depart | +0.4% | 0.0% | −1.4% | −0.2% | −2.1% | −3.1% |
| C | Arrive | −0.3% | −0.4% | 0.0% | 0.0% | −1.0% | +2.9% |
| C | Both | 0.0% | +0.1% | −1.4% | −1.1% | −0.2% | +0.8% |
| C | Matrix | −3.8% | −4.9% | −3.0% | −5.0% | −0.5% | −1.6% |
| C | Mixed | −0.6% | −2.9% | −2.4% | −4.1% | −0.1% | −1.6% |

Compare the p95 of each operation in the two combined workloads.
A dash indicates an operation excluded by the workload filter.

| Graph | Calls | Depart p95 | Arrive p95 | Matrix p95 |
| --- | --- | ---: | ---: | ---: |
| A | Both | −2.9% | −1.3% | — |
| A | Mixed | −2.5% | +0.6% | −1.6% |
| B | Both | +1.3% | −1.4% | — |
| B | Mixed | +1.3% | −1.3% | −3.0% |
| C | Both | −2.0% | +0.8% | — |
| C | Mixed | −2.1% | −1.2% | −6.2% |

For matrices alone the paired CPU reduction was 4.5%, 4.8% and
3.8%. Peak RSS fell by 16.0%, 8.6% and 4.9%. On A, p99 rose by
5.7%. With both journey directions and no matrices, CPU and p95
changed by at most 1.5% in either direction. A single direction
showed more variation. Each of these groups repeats just one
request per direction. This checks contention at repeated points.
It cannot predict latency for an unrelated mix of origins.

The [earlier increase](#repeat-the-tail-measurements) on C did
not recur in this six-pair check. With all six requests combined,
the change in p95 on C was −0.1%. Keep both observations. This
check uses eight clients without retries. The longer waits under
[excess demand](#send-more-requests-than-workers) merit a separate
experiment.

Startup includes the wait for the listening message. First pass
includes the serial requests selected in that group.

| Graph | Calls | Start ms | First pass ms |
| --- | --- | ---: | ---: |
| A | Depart | 26.5 → 27.4 | 24.3 → 24.0 |
| A | Arrive | 27.4 → 27.9 | 20.6 → 20.6 |
| A | Both | 28.1 → 28.7 | 41.6 → 42.4 |
| A | Matrix | 33.7 → 34.1 | 44.6 → 44.7 |
| A | Mixed | 34.0 → 33.6 | 89.4 → 88.2 |
| B | Depart | 85.8 → 83.7 | 65.7 → 64.2 |
| B | Arrive | 88.0 → 89.2 | 48.3 → 47.7 |
| B | Both | 86.3 → 86.7 | 100.4 → 99.7 |
| B | Matrix | 92.8 → 89.6 | 117.2 → 113.8 |
| B | Mixed | 86.7 → 87.6 | 208.1 → 206.7 |
| C | Depart | 109.4 → 110.5 | 628.5 → 637.7 |
| C | Arrive | 110.0 → 109.8 | 594.2 → 585.2 |
| C | Both | 119.6 → 118.1 | 685.3 → 685.8 |
| C | Matrix | 131.6 → 135.5 | 414.6 → 414.2 |
| C | Mixed | 117.8 → 123.5 | 757.8 → 760.5 |
