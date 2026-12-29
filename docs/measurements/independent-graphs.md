# Serve several networks under load

Should a process host one graph, several [independent graphs](../graphs.md)
or a combined network? Use requests that can be answered in all
eligible layouts. Compare every response before using the timings.

## Match the inputs

On 29 December 2026 use `6da4287` with [this host and toolchain](concurrent-routing.md#workload).
Compile the locked release CLI with HTTP and without file exports
(9,902,480 bytes). Exclude compilation and graph building. Use the
standard profile and rebuild the three extracts in format 8. Keep
the graphs read-only, with their own calendars and no live updates.

A and B use one agency time zone and have disjoint maps and feed
keys. For the merged case combine the two PBFs with
`osmium` 4.4.0, using `MergeInputReader.apply` with `simplify=True`.
Build once with all seven schedules. Check that vertices (1,066,642),
directed edges (2,957,384), stops (26,113), linked stops (25,844),
patterns (3,127) and restrictions (16,540) equal the sums of both
inputs. C uses a different time zone. Leave it out of the merged test.

| Files | Bytes |
| --- | ---: |
| A | 52,443,232 |
| B | 176,487,328 |
| C | 226,560,744 |
| A and B combined | 228,926,040 |

Replay the [512 distinct requests](http-recovery.md#vary-the-points-and-request-sizes)
on each graph. Include departures and arrival deadlines, matrix
minutes, journey durations in seconds and routes. Use one thread
on the stream interface as the reference for each layout. Check
row counts and hash the full bytes including terminal records. On
HTTP request eight threads per call and let the process budget
constrain the actual number.

The three independent graphs cover 51,840 cells and routes. In A,
B and C respectively, 1,640, 152 and 591 minute cells are null, and
9, 0 and 5 routes are missing. On the combined graph, all 34,560
values and journeys agree with the separate files. There is one
metadata difference across 256 replies. B adds frequency service,
so all 1,856 minute rows from A now report
`network_has_frequencies: true`. Check this field against the actual
graph. Do not ignore it in the server comparison.

## Hold total capacity constant

Use two workers, two routing threads, eight waiting places and 16
connection slots per independent process. Pool the same totals in
each single process. Set a ten-second queue deadline and a 60-second
query timeout. Set a 2 GiB shared allowance, reserving 128 MiB
resident for A and 384 MiB each for B and C, 128 MiB temporary per
load and 64 MiB per active query. These are test reservations.
[Size them for your own workload](../graphs.md#size-the-shared-budget).

Start the processes together. Measure time from launch until every
listener is open, then until the first simultaneous matrix per
graph has returned and passed verification. Opening the shared
listener leaves every graph cold. The other layouts load up front.
A cold process can still benefit from the OS file cache.

Warm each graph with the first eight calls. For each of two passes
shuffle indices 0 through 511 with one Python `random.Random(82605)`
sequence. Use the same order per graph. Deal calls round-robin to
eight clients per graph and release all clients together. Each
sends the next request after verifying the previous one. Time from
send through response validation, including sockets opened on first
use. Do not retry. Throughput divides all completed calls by warm
wall time, including client setup and teardown.

Run four paired trials of A, B and C, alternating which layout
starts first. For A and B run all six permutations of the three
layouts. All 61,440 warm requests and 540 initial requests matched
their own reference. Each observation uses fresh servers. The
tables show medians across trials, with nearest-rank percentiles
within each trial.

## Compare the deployments

| Graphs | Layout | Clients | Warm p50 ms | p95 ms | p99 ms | Calls/s | Warm wall s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A, B, C | Separate | 24 | 59.9 | 183.5 | 246.5 | 180.7 | 17.00 |
| A, B, C | Shared | 24 | 76.9 | 134.1 | 186.8 | 262.0 | 11.74 |
| A, B | Separate | 16 | 76.9 | 226.4 | 288.2 | 107.5 | 19.06 |
| A, B | Shared | 16 | 101.2 | 189.2 | 230.2 | 134.1 | 15.31 |
| A, B | Merged | 16 | 120.5 | 211.2 | 262.0 | 117.9 | 17.38 |

Sum user and system CPU from launch through exit across server
processes. Sample all server PIDs in one `ps` invocation, waiting
25 ms between samples. Report the largest simultaneous sum and
the sum of individual high-water marks from `wait4`. An individual
peak can occur between samples. Peaks on separate processes need
not occur at the same time. RSS can count shared pages more than
once. The client and sampling process are outside these totals.

| Graphs | Layout | Listening ms | First matrices from launch ms | CPU s | Sampled peak MiB | Sum of peaks MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A, B, C | Separate | 119.5 | 431.0 | 61.41 | 642.8 | 644.4 |
| A, B, C | Shared | 3.2 | 405.6 | 69.96 | 610.9 | 610.9 |
| A, B | Separate | 102.2 | 140.9 | 52.45 | 359.1 | 359.1 |
| A, B | Shared | 4.0 | 135.4 | 60.83 | 350.9 | 350.9 |
| A, B | Merged | 135.2 | 176.5 | 69.14 | 423.0 | 423.0 |

With three graphs the shared process handled 45.0% more calls per
second and used 5.0% less sampled peak RSS than separate processes.
CPU rose 13.9% and p50 rose 28.3%. With two graphs, sharing used
less CPU and memory than merging. The independent servers again
used the least CPU. Compare layouts **within** a group. Elapsed
times drifted during this session. For instance, the two-process
runs ranged from 16.91 to 20.97 seconds.

## Check each graph's wait

| Group | Graph | Separate p50 / p95 ms | Shared p50 / p95 ms | Merged p50 / p95 ms |
| --- | --- | ---: | ---: | ---: |
| Three | A | 47.5 / 70.3 | 74.1 / 106.2 | — |
| Three | B | 124.3 / 229.0 | 83.2 / 176.6 | — |
| Three | C | 53.0 / 81.4 | 75.6 / 109.6 | — |
| Two | A | 53.8 / 80.6 | 97.2 / 146.4 | 116.6 / 169.7 |
| Two | B | 140.2 / 252.2 | 108.7 / 211.4 | 125.2 / 228.8 |

A pool can keep using workers after the smaller jobs finish.
Shorter requests can also queue behind expensive ones. Here B's
p95 fell while A and C both waited longer. This test holds clients
and work constant. Use [fixed arrival rates](../measurements.md#schedule-arrivals-at-a-fixed-rate)
to check a deadline under sustained traffic. Keep process isolation
when workloads need separate capacity or different trust boundaries.

## Leave spare memory available

The first pressure test at `6da4287` exposed a 503 with four
callers. Two callers could also lose an extra idle graph. Four
simultaneous cold readers can legitimately exceed the test budget.
Isolate the second case with [two paused evictions](../../src/bin/viafold/http/graphs/tests/mod.rs)
and a two-client replay.

With the same 1,050 MiB allowance, disable refresh and rotate
A → B → C twelve times. Use two new connections, release both
callers together and advance two request indices per step, starting
at zero. After both replies check residency with `/readyz`. Once
two IDs have been used, the budget fits the current and previous
graphs, temporary load space and both queries. Alternate process
order over four pairs.

| Revision | Matched replies | Unexpected cold IDs in 144 checks | Median CPU s | Wall s | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| `6da4287` | 288 | 68 | 10.65 | 9.89 | 560.6 |
| `74f8a94` | 288 | 0 | 10.69 | 10.00 | 559.5 |

The first reservation used to claim all free bytes while an idle
graph was being destroyed. A concurrent reader could therefore
force another eviction. Charging only the remaining shortfall
preserves the spare capacity. The rotation still loads a new graph
on every step. The result establishes the expected residency,
with little change in total CPU or RSS.

After that change replay one warm pass for each shared layout
at `74f8a94`. All 2,560 additional replies matched. The paired
deployment timings above remain tied to `6da4287`.

## Replace a graph with readers in flight

Reduce the shared budget to 1,050 MiB. Keep the three-graph worker
and connection settings above and check files once per second.
At `74f8a94` (9,902,448 bytes), repeat the following three times
on fresh processes. Use the first 768 matrix origins, the first
1,024 destinations, the first matrix departure and 8,192 cells per
chunk. Request one thread. Limit the client receive buffer to
8 KiB and pause after the first row.

1. Warm A and the older B. Keep a reader of B active. Start a
   reader of C and check that A was evicted. A request to reload A
   now receives the specific graph capacity error. Close C early.
   Reopen A and verify that B is still resident.
2. Replace B atomically with the new file. Wait for the new format
   in inventory. Compare a changed matrix with both revisions'
   serial references on the appropriate side of publication.
3. Keep a new reader of B active. Check that the old and new views
   together still prevent a cold load of A. Finish the older matrix
   and verify all 786,432 cells and the terminal record against the
   old file. The new file would give a different fingerprint.
   Close the new reader early.
4. Rotate through A, C and B six times, using two clients for
   16 calls per graph per rotation. Check the two most recent IDs
   for residency, then verify one more call per graph.

All three old matrices matched. Each process refused both attempts
made while the required bytes were pinned. All 873 rotation and
recovery calls matched after six interrupted streams. The median
server peak was 657.7 MiB, with 17.73 CPU seconds and 13.18 seconds
of wall time including waits. These short trials do not establish
a process memory bound.

## Separate rebuild effects from serving

A second control uses the historical format 7 files from the
[earlier HTTP test](http-recovery.md#vary-the-points-and-request-sizes).
Query every version with the **same** one-thread `6da4287` executable
before comparing servers. C gave identical answers. Rebuild A and
B with successive importers and the inputs used above. Count
changed **responses** relative to the original files, including
geometry and estimates.

| Importer | A of 512 | B of 512 |
| --- | ---: | ---: |
| `1504245` with format 8 and default area policy | 0 | 0 |
| `aed3523` with pedestrian direction checks | 21 | 88 |
| `03627c2` with end-vertex linking | 20 | 88 |
| `bc4920e` with connected one-way approaches | 20 | 88 |
| Current graphs | 20 | 88 |

The [direction rules](../stations.md#check-the-direction-of-a-moving-stairway)
first changed the street, stop and transfer data. One response on
A returned to its original value after end-vertex linking. All
answers at that step matched the final graphs. Rebuilding can
change stop attachment as well as which directions a walk can take.
The observed differences cannot be attributed to the HTTP pool.

| Graph | Changed minute cells | Changed second cells | Changed routes | Routes with a different arrival |
| --- | ---: | ---: | ---: | ---: |
| A | 5 | 2 | 16 | 1 |
| B | 207 | 12 | 3 | 3 |

Of the 212 changed minute cells, 166 increased and 46 decreased.
The differences range from −5 to +2 minutes. No minute cell changed
reachability. On B an estimate flag changed in both the detailed and
compact results. Do not mix builds in a throughput comparison or
extrapolate unchanged reachability to other networks.
