# Matrix walking memory

A process can retain memory after a worker releases its arrays.
The [concurrent Python workload](python-readers.md) showed this after
a burst. To choose what to reduce, compare the live allocations with
the maximum during a search. Then use an ordinary, uninstrumented
release for a CPU and latency comparison. See [the next comparison](point-access.md)
for smaller point labels and a queue ordered by walking time.

## Account for temporary memory

On 29 December 2026 use [the same host, graphs and inputs](concurrent-routing.md#workload).
In a disposable release build, use a separate counting allocator
that forwards to Rust's system allocator. Count requested sizes on
successful allocation and zeroed allocation, subtract them on free,
and replace the old size with the new one on successful reallocation.
Update the maximum on each increase. Snapshot and reset it between
groups, after all replies have been checked. The counters exclude
allocator overhead, temporary copies inside reallocations, native
libraries and thread stacks. Counting changes timing. Use the build
only for the allocation profile.

Start one loopback service per graph with eight workers, eight routing
threads, a five-second queue and a 180-second query limit. Run the
following steps in order.

1. Sample after load. Read the inventory, then the 24 [fixed-speed journeys](../measurements.md#concurrent-requests-across-networks)
   twice with one reader. Send the first eight-by-eight matrix from
   [the concurrent workload](concurrent-routing.md#workload).
2. Release eight readers together. Each reads all 24 routes in order,
   rotating by reader index. Run once and then two groups of three
   rounds, releasing the readers together each round.
3. Repeat with one matrix per reader per round. Close the clients,
   wait 11 seconds and sample again. Reopen a client for one route.
   Check every route and matrix against the stream on `cf7bba1`.
4. Repeat with one worker, one routing thread and one reader.

The columns below use MiB. The route and matrix peaks are the extra
live bytes at the maximum above the bytes still live at the end of
the last group. RSS comes from `ps` at each sampling point.

Compare `4799015` with `7af61c2` once per configuration. Each arrow
connects observations from two separate processes.

### Eight readers

| Graph | Live at load | Live at idle | Extra routes | Extra matrix | RSS at load | RSS at idle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 48.16 → 48.16 | 50.58 → 50.58 | 5.51 → 4.93 | 43.72 → 22.62 | 68.81 → 68.84 | 125.39 → 107.77 |
| B | 161.64 → 161.64 | 168.76 → 168.76 | 7.97 → 7.93 | 122.83 → 87.11 | 243.42 → 245.69 | 336.86 → 300.53 |
| C | 198.59 → 198.59 | 203.37 → 203.37 | 4.50 → 4.64 | 126.18 → 24.77 | 266.91 → 266.31 | 332.16 → 302.72 |

### One reader

| Graph | Live at load | Live at idle | Extra routes | Extra matrix | RSS at load | RSS at idle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 48.16 → 48.16 | 50.58 → 50.58 | 0.75 → 0.75 | 5.48 → 2.87 | 68.81 → 68.72 | 82.92 → 80.69 |
| B | 161.64 → 161.64 | 168.76 → 168.76 | 1.40 → 1.40 | 15.37 → 10.91 | 243.42 → 243.61 | 271.50 → 268.08 |
| C | 198.59 → 198.59 | 203.37 → 203.37 | 0.68 → 0.68 | 15.78 → 3.10 | 266.20 → 266.45 | 291.44 → 277.33 |

## Identify the large allocations

For eight readers the original process retained 2.42, 7.12 and
4.78 MiB of extra live allocations at idle. The resident increases
were 56.58, 93.44 and 65.25 MiB. A single idle sample cannot explain
this difference or exclude slower growth over a longer run.

Count successful allocation requests larger than 2 MiB separately.
In the last 24 matrix calls each original process made 24 such
requests. The total divided by 24 matched the size of one walking
array, eight bytes per vertex. The candidate made none in that
group. Arrival state after a street connector still needs a separate
cost, even for the first visit to a vertex. The [directory](../../crates/kernel/src/transit/walk/labels.rs)
allocates both states together for 64 vertices on the first write.
An index, a list of used blocks and unused space in the final block
add some overhead. A search can still visit the entire graph.

## Check larger walks and smaller chunks

Use the 48 forward pairs per graph from the [native comparison](../measurements.md#compare-native-journeys).
For request number `i` starting at zero, take 18 consecutive pairs
starting at `9 × i` for the first four requests, then five pairs for
the last. Append an unlinked point and the first pair to both axes.
Append the last original origin to the destinations. Use the same
base departure as the first matrix above, the following second and
the base again. Use two minutes with two draws per minute, request
percentiles 99, 10 and 50 and check ascending order.

| Walk limit in minutes | Speed in km/h | Origins | Destinations |
| ---: | ---: | ---: | ---: |
| 1 | 0.8 | 20 | 21 |
| 8 | 3.6 | 20 | 21 |
| 20 | 4.5 | 20 | 21 |
| 45 | 5 | 20 | 21 |
| 120 | 12 | 7 | 8 |

Compare a single-threaded baseline with 65,536 cells per chunk
against one thread with one origin per chunk, four with 65,536 cells
and eight with 1,024. All 46,872 positions agreed byte for byte
in every replay, including 16,740 nulls and 729 zeros. Also check
the repeated rows, columns, departure and terminal counts.

## Compare the ordinary binaries

Use the [mixed matrix workload](concurrent-routing.md#workload) on
`4799015` (9,562,688 bytes) and `7af61c2` (9,563,056 bytes). Keep
the default routing budget, one worker per client, no queue or retry
and six fresh pairs per combination. Run six serial requests, then
24 warm passes of six requests. All 16,200 responses matched.

The tables show separate medians. CPU and peak RSS cover the whole
server process. Start includes launching the service and loading the
graph. The first six calls run after the server starts listening.
Percentages use the median change within each pair.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 4.635 → 4.666 | 116.8 → 93.2 | 0.945 → 0.959 | 3.64 → 3.69 | 14.91 → 15.15 |
| A | 4 | 4.598 → 4.572 | 133.2 → 102.6 | 0.566 → 0.548 | 8.56 → 8.86 | 40.65 → 38.38 |
| A | 8 | 3.851 → 3.848 | 133.0 → 105.1 | 0.462 → 0.448 | 13.56 → 13.98 | 66.26 → 63.71 |
| B | 1 | 18.566 → 18.703 | 341.3 → 302.2 | 3.472 → 3.514 | 21.01 → 21.49 | 39.91 → 40.36 |
| B | 4 | 19.840 → 19.853 | 375.4 → 329.4 | 2.672 → 2.666 | 59.58 → 59.45 | 119.49 → 119.17 |
| B | 8 | 20.123 → 20.151 | 380.5 → 346.6 | 2.559 → 2.554 | 112.45 → 110.37 | 250.63 → 247.31 |
| C | 1 | 13.324 → 12.760 | 401.1 → 294.6 | 2.490 → 2.420 | 7.48 → 6.79 | 46.40 → 46.47 |
| C | 4 | 11.866 → 11.600 | 436.4 → 304.8 | 1.429 → 1.394 | 13.71 → 12.30 | 102.19 → 102.71 |
| C | 8 | 10.426 → 10.518 | 412.6 → 306.0 | 1.125 → 1.142 | 18.80 → 18.30 | 208.03 → 216.07 |

| Graph | Clients | Start ms | First six ms | Warm p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 1 | 43.5 → 44.1 | 72.8 → 75.8 | 15.30 → 15.35 |
| A | 4 | 49.8 → 50.2 | 107.1 → 112.0 | 50.20 → 48.02 |
| A | 8 | 50.0 → 49.5 | 124.1 → 122.3 | 85.46 → 85.49 |
| B | 1 | 146.6 → 147.6 | 170.6 → 165.2 | 41.16 → 43.46 |
| B | 4 | 144.7 → 144.8 | 258.2 → 257.0 | 152.88 → 146.45 |
| B | 8 | 147.5 → 150.5 | 302.9 → 309.0 | 306.43 → 296.85 |
| C | 1 | 182.4 → 186.6 | 922.2 → 923.0 | 46.80 → 46.92 |
| C | 4 | 203.0 → 208.4 | 952.4 → 949.2 | 137.31 → 131.80 |
| C | 8 | 210.8 → 211.8 | 986.3 → 990.8 | 231.64 → 248.72 |

All nine combinations used less peak memory. With eight clients,
peak RSS fell by 21.2%, 8.6% and 25.8%. CPU changed by +0.8%, +0.6%
and −0.1%. The p95 changes were −3.4%, −1.9% and +3.5%. On C with
eight clients, p99 rose by 7.4%. With one client on A, p95 rose
by 1.7% and the median by 1.5%.

To repeat the slowest group, run ten new pairs on C at eight clients
with 64 passes. All 7,800 responses matched. The paired p95 increase
persisted at 2.7%. The earlier p99 increase did not repeat. It fell
by 5.2%. Retain both results. These mixed measurements do not identify
which phase of a request accounts for the higher p95.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| C | 8 | 28.324 → 28.161 | 415.8 → 309.1 | 3.552 → 3.478 | 26.92 → 26.15 | 236.08 → 245.89 |

| Graph | Clients | Start ms | First six ms | Warm p99 ms |
| --- | ---: | ---: | ---: | ---: |
| C | 8 | 178.6 → 180.7 | 897.8 → 904.2 | 296.12 → 282.64 |

## Repeat on a wider search

Use the 48 forward pairs on each graph again, partitioned in the
original order. Each request uses a square of all origins against
all destinations in its group. Take the first departure in that
group, percentiles 10, 50 and 90 and the same service date, seed,
ride and trip limits. Use two different workloads.

- **Wide walks** take the first three groups of four pairs. Allow
  120 minutes at 12 km/h, one minute, one draw and one thread.
- **Long windows** use all four groups of 12 pairs. Allow 20 minutes
  at 4.5 km/h, 12 minutes, two draws per minute and four threads.

For each workload start four fresh pairs in alternating order. Time
launch through the inventory, then each request including reading
all rows from the stream. Require an identical response for each
request across all eight processes. Compare the median CPU seconds,
elapsed seconds and peak MiB per process. Report load and first
request separately in milliseconds. There are too few requests
per process to estimate p95.

| Graph | Workload | CPU s | Wall s | Peak MiB | Load ms | First ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A | wide | 0.235 → 0.242 | 0.238 → 0.244 | 76.2 → 76.9 | 25.6 → 26.0 | 72.2 → 72.5 |
| B | wide | 0.479 → 0.501 | 0.482 → 0.504 | 263.0 → 258.0 | 82.9 → 84.5 | 130.6 → 139.5 |
| C | wide | 0.805 → 0.829 | 0.807 → 0.831 | 284.4 → 291.4 | 106.1 → 109.5 | 481.1 → 487.4 |
| A | window | 0.146 → 0.146 | 0.088 → 0.089 | 85.5 → 75.7 | 29.5 → 29.2 | 13.2 → 13.1 |
| B | window | 6.094 → 6.123 | 1.770 → 1.785 | 292.1 → 275.8 | 129.1 → 133.5 | 364.2 → 365.2 |
| C | window | 0.655 → 0.642 | 0.561 → 0.559 | 324.7 → 272.5 | 113.7 → 112.8 | 384.5 → 384.4 |

The 168 responses matched. All three longer windows used less
memory. The wide walks used 2.6%, 5.9% and 2.8% more CPU within
pairs. On C the median peak was 7.0 MiB higher. The initial storage
saving for short walks does not extend to every search radius.

## Repeat with the installed client

Repeat the [256-round workload](python-readers.md#how-to-reproduce-the-workload)
once per graph with the wheel from `7af61c2` (8,482,928-byte
executable, including file exports). Verify 147,456 full journeys,
1,536 complete matrices, 1,536 partial reads, 1,536 rejected requests
and three post-idle journeys. All checks passed. The 48 samples
each had nine server threads and at most nine TCP descriptors.
One listener and one thread remained after the pause.

| Graph | Loaded MiB | Peak MiB | Pool closed MiB | After 12 s MiB | CPU s | Wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 68.67 | 126.00 | 115.59 | 115.39 | 174.301 | 28.774 | 2.856 | 12.650 |
| B | 243.59 | 359.36 | 307.69 | 307.48 | 711.128 | 109.837 | 13.045 | 32.483 |
| C | 266.62 | 314.64 | 314.61 | 314.41 | 167.437 | 30.757 | 3.327 | 11.340 |

At idle, RSS remained 46.72, 63.89 and 47.79 MiB above startup.
On C the [previous run](python-readers.md#repeat-after-limiting-accepted-connections)
retained 151.50 MiB above startup. These are single runs. The
allocation profiles used shorter groups and a different build.
Neither test establishes a process memory ceiling.
