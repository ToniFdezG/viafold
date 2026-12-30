# Fare matrices with one and eight readers

At a cap of 2.49 the test fare of 2.50 rules out every boarding.
At 2.50 one ride is affordable. At 5.00 a transfer can be useful.
Compare all three cases before using averages to size a service.

The [frequency scan](../../crates/kernel/src/transit/mcraptor/frequency.rs)
keeps the original draw order. It can skip a boarding covered
by an earlier rider only on the same template, with ordered
clocks and a proof that the fare comparison is transitive.
[Enumerating the vehicles](../../crates/kernel/src/transit/mcraptor/frequency/tests.rs)
checks both fare lists, including on loops and at closed calls.
After the final boarding the [transfer pass](../../crates/kernel/src/transit/mcraptor.rs)
can only update a list for a future ride. The final walk to a
destination still runs. See the [clock and ride limits](../../crates/kernel/src/transit/mcraptor/tests.rs).

## Repeat the same batches

On 30 December 2026 compare `16cdc15` and `9926523` on
the [same host and graphs](concurrent-routing.md#workload).
Compile the release drivers before timing. Their sizes are
1,730,632 and 1,729,720 bytes. Only B exercises frequency
boarding in this panel. A and C exercise scheduled service.

Use the [fare panel](../measurements.md#prepare-a-fare-matrix)
and the [same process measurements](fare-tables.md#compare-one-reader-and-eight-readers).
Alternate six pairs of new processes per setting. One reader
uses one or four workers. Eight readers share the graph and use
one worker each. Compare each set of readers with each other
and with the previous version. For priced batches also compare
against independent calls on `16cdc15`. All 116,640 priced and
23,328 unpriced positions agreed, including missing values.
Each priced panel over A, B and C contains 469 missing values
among 972 positions.

CPU includes user and system time. CPU, wall time and peak
resident memory cover the entire process. Load includes inputs
and the starting fare structure. Setup covers batch construction.
Use the median across processes, taking each process's median
for setup and matrix times. The nearest rank p95 includes the
first matrix and pools all 54 calls per version with one reader
or 432 with eight readers.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.085 → 0.075 | 0.088 → 0.077 | 69.5 → 69.3 | 33.3 → 34.6 | 1.53 → 1.58 | 3.12 → 3.26 | 11.31 → 6.60 |
| B | 1 | 1 | 0.988 → 0.311 | 0.991 → 0.313 | 254.5 → 252.0 | 86.9 → 85.9 | 3.92 → 4.52 | 121.44 → 18.29 | 167.30 → 47.95 |
| C | 1 | 1 | 0.142 → 0.132 | 0.143 → 0.133 | 267.9 → 267.3 | 105.9 → 103.7 | 3.04 → 2.77 | 1.38 → 1.33 | 4.20 → 2.14 |
| A | 1 | 4 | 0.101 → 0.091 | 0.070 → 0.067 | 72.5 → 71.0 | 39.3 → 39.6 | 1.69 → 1.71 | 1.29 → 1.29 | 4.53 → 2.99 |
| B | 1 | 4 | 1.376 → 0.456 | 0.606 → 0.265 | 270.0 → 259.6 | 125.2 → 128.2 | 5.22 → 6.72 | 60.72 → 8.85 | 99.06 → 23.95 |
| C | 1 | 4 | 0.152 → 0.148 | 0.139 → 0.140 | 269.4 → 268.4 | 110.8 → 113.0 | 3.31 → 3.16 | 0.51 → 0.51 | 1.48 → 0.90 |
| A | 8 | 1 | 0.796 → 0.613 | 0.173 → 0.140 | 96.2 → 93.2 | 58.7 → 59.7 | 3.35 → 3.34 | 6.00 → 6.03 | 22.57 → 12.58 |
| B | 8 | 1 | 18.643 → 4.328 | 2.616 → 0.732 | 337.8 → 317.7 | 171.2 → 177.1 | 11.33 → 11.90 | 329.55 → 40.78 | 508.06 → 125.02 |
| C | 8 | 1 | 0.498 → 0.422 | 0.195 → 0.185 | 293.2 → 288.6 | 133.0 → 133.0 | 5.72 → 5.54 | 2.18 → 2.07 | 8.18 → 4.18 |

With eight readers the p95 decreased on all three graphs.
On B process CPU fell from 18.643 to 4.328 seconds. Its setup
time increased, as the table below shows. On A the median
matrix time rose slightly with one worker, both with one and
eight readers. On C the wall time for one reader with four
workers rose by 1 ms. These are local results. Changes that
small need repetitions on another host.

## Compare the first window with its repeat

For one reader, take the median matrix time in milliseconds
across the six processes at each cap. Each pair of columns
compares the first call of a new batch with the return to
the same window after shifting the departure. The graph
stays loaded across the three caps.

| Graph | Workers | First 2.49 | Repeat 2.49 | First 2.50 | Repeat 2.50 | First 5.00 | Repeat 5.00 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1.16 → 1.13 | 0.24 → 0.22 | 4.15 → 4.11 | 3.03 → 3.11 | 10.83 → 6.59 | 10.09 → 5.65 |
| B | 1 | 6.53 → 4.83 | 5.90 → 4.14 | 121.40 → 18.29 | 124.63 → 17.43 | 162.52 → 42.74 | 159.25 → 42.07 |
| C | 1 | 0.62 → 0.53 | 0.30 → 0.23 | 1.70 → 1.63 | 1.31 → 1.32 | 4.14 → 2.11 | 3.70 → 1.88 |
| A | 4 | 0.56 → 0.50 | 0.16 → 0.15 | 1.66 → 1.66 | 1.18 → 1.21 | 4.04 → 2.61 | 3.81 → 2.24 |
| B | 4 | 2.98 → 2.03 | 2.32 → 1.64 | 60.11 → 8.85 | 60.99 → 8.28 | 79.70 → 20.07 | 92.87 → 19.80 |
| C | 4 | 0.28 → 0.26 | 0.14 → 0.12 | 0.67 → 0.68 | 0.46 → 0.48 | 1.48 → 0.88 | 1.21 → 0.71 |

On A and C the largest reduction came at 5.00, where the second
ride is affordable. Some repeated calls at 2.50 took slightly
longer. On B elapsed times decreased at all three caps. A
workload consisting only of two-ride requests would give a
different picture from a mix of the three caps.

## Separate allocation requests from peak memory

In a separate release build, count sizes requested from the
system allocator after loading the graph, inputs and starting
fare structure. Count each allocation and reallocation once.
Charge a reallocation the new size for cumulative requests,
and subtract the old size for live bytes. Subtract the initial
live bytes from the peak and the final reading. The last reading
includes the results still held by the driver. This excludes
allocator overhead, stack space and memory retained by the
system allocator after release. Use the process measurements
above for resident memory and CPU.

Use one worker per reader and the median of three processes.
The instrumented executables occupy 1,779,352 and 1,778,712
bytes. Verify the same results against independent calls.

| Graph | Readers | Extra live peak MiB | Requests | Requested MiB | Still live KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 3.07 → 2.69 | 78,205 → 34,227 | 35.9 → 18.2 | 6.0 → 6.0 |
| B | 1 | 10.71 → 8.84 | 168,239 → 84,297 | 152.7 → 70.5 | 6.2 → 6.2 |
| C | 1 | 3.52 → 2.68 | 68,195 → 30,908 | 50.6 → 21.8 | 5.7 → 5.7 |
| A | 8 | 24.10 → 21.34 | 625,204 → 273,725 | 285.3 → 145.7 | 37.7 → 37.7 |
| B | 8 | 85.25 → 70.72 | 1,345,197 → 673,660 | 1,219.3 → 562.1 | 37.9 → 37.9 |
| C | 8 | 26.75 → 20.99 | 544,426 → 246,277 | 402.0 → 172.2 | 37.4 → 37.4 |

A [worker](../../crates/kernel/src/transit/mcraptor/bags.rs)
retains room for two entries per list at reset. Larger lists
remain complete during routing. A [regression test](../../crates/kernel/src/transit/mcraptor/bags/tests.rs)
keeps 512 incomparable arrivals at one stop and checks the
next draw. The total requested bytes include repeated use of
the same memory. On B with eight readers the cumulative drop
was 657.2 MiB. The live peak fell by 14.53 MiB and the process
peak fell by 20.1 MiB.

## Check setup and unpriced queries

These processes stop after setting up the three priced batches.
On B the new per-template bounds cost about 0.6 ms per
preparation and 0.5 MiB at peak in this test. This may matter
to clients that prepare many short-lived searches.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.031 → 0.031 | 0.033 → 0.032 | 68.7 → 68.5 | 24.2 → 24.2 | 1.02 → 1.01 |
| B | 1 | 1 | 0.102 → 0.103 | 0.105 → 0.106 | 248.8 → 249.3 | 81.3 → 80.6 | 3.46 → 4.11 |
| C | 1 | 1 | 0.131 → 0.129 | 0.132 → 0.130 | 267.1 → 266.8 | 111.4 → 110.4 | 3.25 → 2.97 |
| A | 1 | 4 | 0.030 → 0.030 | 0.031 → 0.031 | 68.7 → 68.6 | 23.4 → 23.2 | 0.98 → 0.97 |
| B | 1 | 4 | 0.104 → 0.106 | 0.106 → 0.108 | 248.8 → 249.3 | 82.4 → 82.6 | 3.53 → 4.15 |
| C | 1 | 4 | 0.132 → 0.130 | 0.133 → 0.132 | 267.0 → 267.0 | 111.5 → 111.6 | 3.20 → 3.00 |

Repeat the same windows without a fare structure. These calls
use the range timetable. Both routing paths draw frequency
offsets in blocks with the [same scalar sequence](../../crates/kernel/src/transit/raptor/preparation.rs).

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.037 → 0.036 | 0.038 → 0.038 | 67.2 → 67.3 | 25.4 → 25.3 | 0.22 → 0.22 | 0.56 → 0.57 | 1.36 → 1.34 |
| B | 1 | 1 | 0.233 → 0.235 | 0.235 → 0.238 | 248.6 → 248.5 | 86.6 → 85.1 | 3.88 → 3.79 | 14.05 → 13.70 | 18.54 → 15.99 |
| C | 1 | 1 | 0.129 → 0.127 | 0.130 → 0.129 | 265.1 → 265.2 | 109.6 → 108.1 | 1.60 → 1.62 | 0.47 → 0.44 | 0.90 → 0.87 |
| A | 1 | 4 | 0.038 → 0.038 | 0.035 → 0.034 | 68.1 → 68.1 | 25.4 → 25.2 | 0.24 → 0.24 | 0.25 → 0.24 | 0.51 → 0.50 |
| B | 1 | 4 | 0.272 → 0.262 | 0.183 → 0.179 | 255.4 → 255.4 | 97.3 → 97.4 | 4.53 → 4.36 | 6.40 → 5.98 | 7.44 → 7.16 |
| C | 1 | 4 | 0.130 → 0.128 | 0.128 → 0.125 | 265.6 → 265.6 | 109.6 → 106.8 | 1.64 → 1.65 | 0.19 → 0.19 | 0.37 → 0.37 |

The unpriced path showed small changes in both directions.
For example CPU rose by 2 ms on B with one worker. On C with
four workers the median rounded to 0.19 ms in both versions.
No changes to the saved graphs, seed policy, walk limits or
worker defaults were needed.
