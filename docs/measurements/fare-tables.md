# Prepare a fare table on a route with repeated stops

The [fare search](../../crates/kernel/src/transit/mcraptor.rs)
can board a different trip when it visits a stop again. At each
position it needs to know whether the stop occurs earlier, later,
or both. On a loop A–B–A–C–A the middle A has both flags. The
first A has only the later flag and the last A only the earlier
one. Treating every repeat as a last visit could discard a rider
before another boarding opportunity.

The [table builder](../../crates/kernel/src/transit/mcraptor/timetable.rs)
marks stops on the outward pass and clears each mark on the first
encounter going back. One bit per graph stop is available to the
entire batch during preparation. Each additional pattern takes
linear time in its number of positions to label repeats. Only a
pattern with active trips and a loop keeps a flag pair per position.
The [position tests](../../crates/kernel/src/transit/mcraptor/timetable/tests.rs)
use the old prefix and suffix searches as a reference. They also
compare all arrival and departure slots against their source trips.

## Isolate the stop scan

Compare `2cab58e` and `16cdc15` on 30 December 2026 on the
[same host](concurrent-routing.md#workload). Build the release
kernel before timing. A local test driver duplicates a scheduled
fixture trip and pattern with all services active, no frequency
periods and no links. Clock `i` is `63 × i` seconds for both
arrival and departure. Use consecutive stop numbers, wrapping
at the indicated period for a loop. These are synthetic inputs
to table preparation only. They do not model complete networks.

Alternate eight pairs of processes per row. Within a process
repeat the build nine times for up to 512 positions, except seven
times for 8,192 trips. Use five builds for 32,768 positions.
Report the median of the process medians excluding each first
build. CPU (user plus system), elapsed time and peak resident
memory cover the whole process including fixture setup. Report
their medians. The two test executables occupy 6,802,000 and
6,875,792 bytes, including the other kernel tests.

| Positions | Trips | Patterns | Repeat after | Build ms | CPU ms | Wall ms | Peak MiB |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 20 | 5 | 5,000 | — | 1.86 → 1.53 | 20.71 → 16.88 | 21.44 → 17.60 | 8.46 → 7.95 |
| 20 | 5 | 5,000 | 15 | 1.82 → 1.59 | 20.14 → 17.95 | 20.90 → 18.67 | 8.46 → 8.20 |
| 45 | 120 | 500 | — | 3.58 → 3.42 | 35.27 → 33.29 | 36.10 → 34.05 | 17.64 → 17.55 |
| 70 | 70 | 1,000 | 51 | 7.21 → 6.58 | 69.29 → 62.22 | 70.36 → 63.21 | 26.32 → 26.45 |
| 512 | 10 | 250 | — | 4.93 → 2.39 | 46.80 → 24.09 | 47.64 → 24.92 | 10.27 → 9.96 |
| 32,768 | 1 | 1 | — | 46.36 → 0.25 | 233.78 → 3.98 | 235.40 → 4.93 | 5.83 → 5.77 |
| 32,768 | 1 | 1 | 2,048 | 4.92 → 0.18 | 26.90 → 3.21 | 27.68 → 4.02 | 5.81 → 5.82 |
| 256 | 8,192 | 1 | — | 5.27 → 4.84 | 39.98 → 37.74 | 41.04 → 38.79 | 21.81 → 21.83 |

On the long pattern without repeats, with a 0.1 ms deadline all
40 builds on each version stopped. Median time to return changed
from 44.82 to 0.101 ms. With a 1 ms deadline the new version
completed all 40. With 8,192 trips and a 1 ms deadline both stopped
all 56 builds. Median time to return fell from 5.32 to 1.001 ms.
The checks are cooperative. They cannot interrupt an allocation
or guarantee a particular delay.

## Compare one reader and eight readers

Use the [fare panel](../measurements.md#prepare-a-fare-matrix),
including its stop pairs, service dates, three caps, seed and
repeated first window. Each reader uses one worker and owns its
three batches. Readers start together on one reloaded network.
Alternate six pairs of new processes per row. Compare every
reader with the other readers, both versions and, for priced
batches, separate queries on the first version. All 104,976 priced
and 11,664 unpriced values matched, including missing values.
The 972 priced positions per reader across all three graphs
include 469 missing values.

The release drivers occupy 1,734,504 and 1,730,632 bytes. Report
median process CPU, wall time and peak resident memory. Load
includes the graph, inputs and fare structure. Setup covers batch
preparation including access and egress work. Report the median
of each process's median batch setup time and matrix time. Pool
the matrix times, including each first request, for the nearest
rank p95. Each row for one reader has 54 matrix calls per version,
each row for eight readers has 432. Setup-only rows stop after
preparing the three batches.

| Graph and run | Readers | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A setup | 1 | 0.030 → 0.030 | 0.032 → 0.032 | 68.9 → 68.7 | 23.6 → 23.6 | 1.03 → 0.98 | — | — |
| B setup | 1 | 0.104 → 0.103 | 0.106 → 0.105 | 249.2 → 248.8 | 80.2 → 80.8 | 3.70 → 3.38 | — | — |
| C setup | 1 | 0.136 → 0.134 | 0.137 → 0.136 | 267.1 → 267.0 | 115.4 → 113.6 | 3.09 → 3.24 | — | — |
| A priced | 1 | 0.072 → 0.074 | 0.074 → 0.076 | 69.6 → 69.5 | 28.5 → 28.6 | 1.30 → 1.25 | 2.49 → 2.55 | 9.69 → 9.49 |
| B priced | 1 | 1.031 → 1.007 | 1.032 → 1.008 | 254.7 → 254.5 | 93.3 → 87.9 | 4.38 → 4.14 | 132.77 → 124.07 | 170.68 → 193.03 |
| C priced | 1 | 0.146 → 0.145 | 0.148 → 0.147 | 268.1 → 267.9 | 109.1 → 108.1 | 2.97 → 3.09 | 1.37 → 1.41 | 4.09 → 4.22 |
| A unpriced | 1 | 0.035 → 0.035 | 0.037 → 0.037 | 67.4 → 67.2 | 23.9 → 24.1 | 0.23 → 0.21 | 0.56 → 0.54 | 1.30 → 1.33 |
| B unpriced | 1 | 0.226 → 0.227 | 0.228 → 0.229 | 248.6 → 248.6 | 83.5 → 83.7 | 3.65 → 3.69 | 13.02 → 13.22 | 14.91 → 14.92 |
| C unpriced | 1 | 0.128 → 0.128 | 0.130 → 0.130 | 264.9 → 265.1 | 107.8 → 107.6 | 1.67 → 1.61 | 0.45 → 0.44 | 0.91 → 0.90 |
| A priced | 8 | 0.723 → 0.750 | 0.147 → 0.155 | 97.1 → 96.5 | 51.9 → 49.5 | 3.14 → 3.14 | 5.25 → 5.79 | 20.51 → 20.90 |
| B priced | 8 | 19.138 → 18.655 | 2.670 → 2.635 | 345.5 → 326.4 | 182.1 → 184.6 | 12.12 → 12.16 | 339.36 → 324.94 | 506.94 → 492.90 |
| C priced | 8 | 0.508 → 0.513 | 0.200 → 0.201 | 293.6 → 293.1 | 136.6 → 136.9 | 6.05 → 5.89 | 2.20 → 2.25 | 7.83 → 8.14 |

The long synthetic line shows the cost of scanning both sides
of every position. Most time on B goes into routing. Even with
a smaller median, single-reader p95 rose by 22.35 ms. The change
with eight readers went in the other direction. On A and C
several matrix times rose slightly. Keep both levels of concurrency
in further comparisons.

On a separate instrumented build of `16cdc15`, take the median
of three runs with one reader. On B, 876 of 970 ms inside the
fare router went into frequency patterns, with 313,638,995
attempts to alight. A and C had none of these attempts. Timers
inside each pattern add overhead. The [follow-up comparison](fare-rounds.md)
checks frequency boarding and fare dominance against a literal
expansion before skipping work.
