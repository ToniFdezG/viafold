# Isolate concurrent requests by graph

Use [per-ID admission](../graphs.md#limit-requests-per-graph) when
admitting a burst on one network would keep other callers waiting.
Check the proportion of **all scheduled calls** that meet their
deadline. Counting only accepted calls hides the cost of refusals.

The following measurements at `ba7275a` and `92b1998` used separate
worker and queue permits. Both versions could briefly count a caller
against both limits during handoff. The [current scheduler](../../src/bin/viafold/http/admission.rs)
returns the waiting place when it assigns a worker.

## Match the requests and resources

On 29 December 2026 use `ba7275a` on [the same host](concurrent-routing.md#workload)
as the [deployment comparison](independent-graphs.md#match-the-inputs).
Use its three format 8 files (455,491,304 bytes in total), the same
512 requests and single-threaded stream answers per graph. Build
the locked release CLI with HTTP and without file exports (9,906,976
bytes). Exclude compilation and graph building. Use no live updates.

Allow six workers, six routing threads, 24 waiting places and 192
connections in total. Give each separate process one third of each.
Use a 100 ms queue timeout and a 60 s query timeout. Keep the same
[shared reservations](independent-graphs.md#hold-total-capacity-constant).
For each capped run apply the same limit to **every** ID. Restrict
each to eight waiting places and the indicated number of workers.
In the shared baseline any ID can use all workers and waiting places.

Start new servers each time. Warm all three graphs in parallel with
their first eight calls and check them again after the run. Use the
HTTP `100 Continue` handshake for every call. Include the connection,
headers and reply through permission to upload in the admission time.
Include the upload, computation, response and verification in the
remaining client time. Check each response byte for byte by digest,
including the terminal record. Count an explicit refusal separately.
Do not retry or discard late replies.

## Schedule all three graphs

In Python 3.13 seed one `random.Random` with 82605 plus the trial
number, starting at one. Shuffle each graph's 512 indices separately
in order A, B, C. For each index position draw a permutation of the
three IDs with `sample` and take that position from each shuffled list
in the drawn order. Repeat for two passes without resetting the
generator. Schedule the 3,072 calls at equal intervals with 64
[client slots](../measurements.md#schedule-arrivals-at-a-fixed-rate)
and a **150 ms** deadline from scheduled arrival to verified reply.

Run four trials at each rate. Number the layouts from zero
in the order separate, shared, four per ID, three per ID. Run
`0 1 3 2`, `1 2 0 3`, `2 3 1 0` and `3 0 2 1`. Alternate ascending
and descending rates.
Each row combines 12,288 arrivals. Sum counts and take medians of
run metrics, using nearest-rank percentiles within each run.

## Count all arrivals

All 108,005 completed responses matched their own reference. The
servers refused 39,447 requests. Four scheduled calls expired before
dispatch. No client ran out of slots. Of the verified replies, 100,625
met the deadline and 7,380 arrived late. All 2,304 additional checks
before and after the runs matched.

| Calls/s | Layout | On time | Late | Refused | Unsent | On time % | p50 ms | p95 ms | p99 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 192 | Separate | 10301 | 536 | 1451 | 0 | 83.8 | 22.7 | 156.5 | 247.4 |
| 192 | Shared | 10457 | 794 | 1037 | 0 | 85.1 | 76.5 | 166.1 | 251.5 |
| 192 | 4 per ID | 10725 | 743 | 816 | 4 | 87.3 | 42.6 | 181 | 273.7 |
| 192 | 3 per ID | 10524 | 720 | 1044 | 0 | 85.6 | 28.2 | 175 | 260.7 |
| 288 | Separate | 9018 | 437 | 2833 | 0 | 73.4 | 31.8 | 144.3 | 250.4 |
| 288 | Shared | 6851 | 939 | 4498 | 0 | 55.8 | 116.2 | 212.8 | 278.9 |
| 288 | 4 per ID | 8563 | 654 | 3071 | 0 | 69.7 | 77.4 | 169.4 | 261.9 |
| 288 | 3 per ID | 8849 | 586 | 2853 | 0 | 72.0 | 78.2 | 161.6 | 267.7 |
| 384 | Separate | 7467 | 337 | 4484 | 0 | 60.8 | 82.5 | 144 | 265.2 |
| 384 | Shared | 5159 | 695 | 6434 | 0 | 42.0 | 115.6 | 208.4 | 281.8 |
| 384 | 4 per ID | 6320 | 480 | 5488 | 0 | 51.4 | 99.4 | 162 | 270 |
| 384 | 3 per ID | 6391 | 459 | 5438 | 0 | 52.0 | 101.6 | 162 | 281 |

Percentiles cover only completed requests, from sending the headers
through verification. The deadline also counts client dispatch delay.
At 288 and 384 calls/s, three workers per ID completed more requests
on time than the shared baseline in each of four paired trials.
At 192 calls/s the shared baseline won the first three trials and
lost the fourth. It completed 2,985 calls on time in the first
and 2,027 in the fourth. This host was not isolated. Treat small
differences as inconclusive.

## Check which calls benefit

At 288 calls/s, each graph accounted for 4,096 calls per layout,
including 1,024 routes. The following percentages count timely
answers across all request shapes. The refusal counts cover routes
alone. A cap can improve the overall result by moving refusals
to the graph with the most expensive work.

| Layout | A on time % | B on time % | C on time % | A routes refused | B routes refused | C routes refused |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Separate | 98.2 | 27.0 | 95.0 | 20 | 625 | 48 |
| Shared | 61.7 | 43.2 | 62.4 | 390 | 338 | 387 |
| 4 per ID | 89.5 | 33.7 | 85.9 | 111 | 517 | 144 |
| 3 per ID | 94.2 | 31.7 | 90.2 | 66 | 567 | 95 |

With three workers per ID, A and C both exceeded 90% on time.
B fell from 43.2% to 31.7%, including 567 refused routes. Separate
processes extended this tradeoff. An aggregate improvement is
insufficient if each graph must meet a service target.

## Compare resources

Use the [same CPU and RSS accounting](independent-graphs.md#compare-the-deployments).
Sum server user and system time from launch through exit, including
warmup and recovery. Sample combined RSS with 25 ms between probes.
Also sum the individual process peaks. Warm wall time includes
verification and draining the last requests. Throughput counts all
verified calls, including late replies, per second of warm wall time.

| Calls/s | Layout | Warm wall s | Verified/s | CPU s | Sampled peak MiB | Sum of peaks MiB |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 192 | Separate | 16.11 | 165.2 | 67.57 | 627.5 | 628.3 |
| 192 | Shared | 16.09 | 181.3 | 91.36 | 590.9 | 593.1 |
| 192 | 4 per ID | 16.11 | 176.7 | 91.22 | 594.6 | 594.7 |
| 192 | 3 per ID | 16.14 | 174.9 | 84.21 | 600.2 | 600.2 |
| 288 | Separate | 10.8 | 222.7 | 57.79 | 635.7 | 635.7 |
| 288 | Shared | 10.79 | 175.1 | 64.45 | 585.9 | 585.9 |
| 288 | 4 per ID | 10.81 | 219.3 | 63.65 | 604.7 | 604.7 |
| 288 | 3 per ID | 10.79 | 218.5 | 63.37 | 562.4 | 562.5 |
| 384 | Separate | 8.14 | 239.8 | 48.89 | 632.8 | 636 |
| 384 | Shared | 8.17 | 176.9 | 48.98 | 593.4 | 593.5 |
| 384 | 4 per ID | 8.17 | 210.8 | 48.41 | 576.8 | 577.1 |
| 384 | 3 per ID | 8.16 | 205.9 | 48.71 | 600.1 | 600.2 |

The capped shared process used less sampled peak RSS than separate
processes in these runs. At 288 calls/s the three-worker cap still
used more CPU than separate processes. The mixes of accepted work
differ. A smaller server CPU total under heavier overload cannot
demonstrate a faster algorithm.

## Leave only one graph active

Repeat with just one ID receiving scheduled calls. Keep all graphs
resident. Keep the warmup and final checks on all three. Use the
same shuffled sequence as before, then remove the other IDs. This
leaves 1,024 calls in each run. Try all six permutations of the
three shared layouts, with trials numbered 1 through 6. Use 256
calls/s for A and C and 128 for B. Compare **within** a graph.

All 35,932 completed replies and 2,592 warmup and recovery calls
matched. There were 19,362 refusals and two missed dispatches.
Each row covers 6,144 scheduled calls.

| ID | Layout | On time | Late | Refused | Unsent | On time % | p95 ms | Wall s | CPU s | Sampled peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Shared | 5926 | 31 | 187 | 0 | 96.5 | 124.4 | 4.02 | 21.41 | 547.4 |
| A | 4 per ID | 4740 | 15 | 1388 | 1 | 77.1 | 91.2 | 4.05 | 18.33 | 576.9 |
| A | 3 per ID | 4222 | 14 | 1908 | 0 | 68.7 | 90.9 | 4.05 | 14.57 | 578.1 |
| B | Shared | 1578 | 1840 | 2725 | 1 | 25.7 | 365.3 | 8.25 | 48.61 | 595.6 |
| B | 4 per ID | 1591 | 1026 | 3527 | 0 | 25.9 | 305.7 | 8.2 | 34.59 | 597.4 |
| B | 3 per ID | 1443 | 762 | 3939 | 0 | 23.5 | 284.5 | 8.18 | 26.58 | 561.8 |
| C | Shared | 4727 | 361 | 1056 | 0 | 76.9 | 139.6 | 4.07 | 24.18 | 568.5 |
| C | 4 per ID | 4038 | 2 | 2104 | 0 | 65.7 | 100.1 | 4.06 | 18.6 | 548 |
| C | 3 per ID | 3603 | 13 | 2528 | 0 | 58.6 | 97.9 | 4.07 | 14.91 | 539.5 |

With only A active, limiting the graph to three workers reduced p95
for verified replies but left 1,704 fewer answers on time. On B,
four workers had an almost identical timely share to six and refused
802 more calls. A lower p95 or a smaller CPU total by itself can
therefore be misleading.

Leave admission shared unless reserving room for another workload
justifies the loss. Check the deadline for each graph and operation
under both sustained and uneven demand. The limits govern concurrent
requests. There is no guaranteed minimum service rate.

## Exercise a full queue

On Linux or macOS with the [build tools](../installation.md), run

```sh
. ./scripts/env.sh
cargo build --locked --release --no-default-features --features http --bin viafold
uv run --no-project --python 3.13 python -IB scripts/check_graphs.py \
  target/release/viafold --queued 512 --bursts 24
```

This local check builds three small synthetic networks. Allow at
least 1,024 open files per process for this example. Use 1 to 512
waiting sockets and 1 to 24 bursts. CI uses two bursts of 16.
Reuse each socket that delivered a complete admitted reply. The
largest test opens at most 6,705 upload connections during these
bursts. Reopening every socket would require 18,504 connections.
That version of the check exhausted the client ports on this host.
Allow the local port range to recover between large runs.

Each burst holds two active uploads and fills the selected ID's queue.
An extra request must fail before uploading. While both workers
remain occupied, close the sending side of every other waiting
connection. Require a reply from the server on each closed upload
before replacing it. This avoids inferring queue state from a sleep.

Send an early byte on a surviving connection if there is one. Release
the first worker. Every queued request must now finish, including
the replacements. Drop the other active upload. Check inventory,
readiness, health, routes and matrices against the [isolated controls](../../scripts/check_graphs.py).
The script also checks graph and timetable replacement.

With `92b1998` the [server watches for EOF](../../src/bin/viafold/http/transport/upload.rs)
while an upload is waiting. The original implementation could hold
a place for a disconnected client until admission or timeout.
Run three bursts of 48 disconnections for each of five cases, replacing
callers after 75 ms while both workers are still busy. Close the whole
socket and check for additional refusals. Use eight overflow calls
before disconnecting and one excess call when replacing the waiters.

| Request before disconnect | Extra refusals at `ba7275a` | At `92b1998` |
| --- | ---: | ---: |
| Headers awaiting HTTP 100 | 144 | 0 |
| First five of 13 bytes sent with headers | 144 | 0 |
| GET inventory | 0 | 0 |
| Complete inventory sent with headers | 0 | 0 |
| Complete inventory sent after the queue filled | 0 | 0 |

These are limits on observed disconnections. A byte waiting in the
socket can mask a later close until admission or timeout. Clients
should wait for permission before uploading.

## Check idle resources over repeated bursts

Use the same three fixtures without live updates. Start one process
at `92b1998` with eight workers, eight routing threads, 560 accepted
sockets, 520 waiting places and an eight-second queue deadline. Set
a 512 MiB allowance and limit each graph to two workers and 512
waiters. Warm all three with inventory, clock, matrix and route
calls, then use each in turn for one burst per cycle. Keep the two
uploads open, fill the queue, reject eight extra calls, disconnect 256
waiters and offer 257 replacements. Require exactly one more refusal.
As in the five-case check, close sockets completely. Complete one
active call, disconnect the other and verify the queue drains.
Leave the same process idle for 11 seconds after each cycle.

Across eight cycles, verify 12,480 results, 144 probes, 216 expected
refusals and 6,144 replacement places. Each idle check found one
thread and the listening socket. CPU was 0.69 s over 91.45 s of
wall time including the idle periods. Peak RSS from `wait4` was
19.03 MiB. Sampled RSS was 3.67 MiB on startup, 6.88 MiB after
warmup and 17.80 MiB after the last idle interval. The eight idle
readings ranged from 5.09 to 18.97 MiB. This short run cannot
establish a long-term memory bound.

## Verify the change on equal completed work

Repeat the [24-client comparison](independent-graphs.md#hold-total-capacity-constant)
with the three independent graphs in one process. Keep the 48
connections, 10 s wait, six workers and six routing threads. Use no
per-ID limits. Compare direct uploads with waiting for HTTP 100.
After checking the first matrix and eight warmup calls on each graph,
run one shuffled pass of 512 requests per graph.

Use eight paired trials for each upload method. In the first four use
the same orders as the fixed-rate study, numbering the cases from
zero as direct before, direct after, confirmed after and confirmed
before. In the last four exchange the binaries. The release executable
grew from 9,906,976 to 9,912,608 bytes. All 49,152 timed calls and
864 initial checks matched their references without retries.

| Upload | Revision | Wall s | Verified/s | p50 ms | p95 ms | p99 ms | CPU s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Direct | `ba7275a` | 9.26 | 165.89 | 122.84 | 205.71 | 285.9 | 55.45 | 609.7 |
| Direct | `92b1998` | 8.74 | 175.85 | 116.55 | 192.69 | 263.71 | 52.92 | 611.21 |
| After HTTP 100 | `ba7275a` | 9.01 | 170.51 | 120.53 | 206.44 | 277.51 | 53.65 | 611.46 |
| After HTTP 100 | `92b1998` | 8.87 | 173.38 | 117.55 | 205.19 | 268.22 | 52.58 | 612.44 |

The table shows medians across the eight trials. Server CPU was lower
in 13 of the 16 pairs. Median peak RSS increased by 1.51 MiB with
direct uploads and 0.98 MiB with confirmation. Elapsed times varied
substantially. For example, p95 with direct uploads rose by 51 ms
in one pair and fell by 45 ms in another. This comparison checks
for overhead. It does not establish a general speed improvement.

## Return a waiting place during assignment

At `ae35f1d`, use one ordered queue per limited graph and one for the
remaining callers. When a worker finishes, [assign it to the oldest
eligible caller](../../src/bin/viafold/http/admission.rs). Release the
waiting place at the same time. [Pause the next caller](../../tests/support/http_admission.rs)
before it resumes. In the previous version a new arrival could receive
a busy response while this caller held a worker and a waiting place.
The Linux package check recorded a busy reply under full demand.
It did not record the state at refusal.

First [compare with a linear scan](../../tests/support/http_admission_model.rs)
over 50,000 steps. Reuse 8,192 places across four concurrent runtimes.
Fill the largest queue in memory and cancel every second entry.
Check that all 32,767 replacements start after the retained waiters.
For live sockets use the [512-place check](#exercise-a-full-queue).
With the installed package run [the upload test](../../scripts/measure_uploads.py)
128 times per mode with `--clients 32 --calls 64 --bytes 1048576`,
adding `--wait-for-admission` for the second mode. All 16,384 timed
uploads matched on macOS without retries.

Repeat the [same eight pairs per upload method](#verify-the-change-on-equal-completed-work)
on 29 December 2026 with `92b1998` as the baseline. The HTTP
executable grew from 9,912,608 to 9,928,752 bytes. Use the same
host and inputs. A separate idle server remained resident during
these trials. Exclude its resources. All 49,152 timed replies and
864 initial checks matched.

| Upload | Revision | Wall s | Verified/s | p50 ms | p95 ms | p99 ms | CPU s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Direct | `92b1998` | 6.79 | 226.34 | 90.47 | 155.35 | 208.9 | 40.77 | 615.04 |
| Direct | `ae35f1d` | 6.89 | 223.03 | 90.55 | 165.22 | 213.74 | 40.82 | 617.93 |
| After HTTP 100 | `92b1998` | 7.06 | 217.64 | 94.21 | 157.85 | 223.81 | 42 | 615.76 |
| After HTTP 100 | `ae35f1d` | 7.14 | 215.24 | 95.53 | 166.94 | 221.37 | 41.75 | 610.61 |

Median CPU and peak RSS changed by less than 1% in both modes.
Median p95 rose by 6.4% for direct uploads and 5.8% with confirmation.
Within pairs, p95 rose in nine of 16 comparisons. Deltas ranged from
−11 to +26 ms for direct uploads and −14 to +36 ms with confirmation.
The direct baseline itself ranged from 125 to 185 ms. The change fixes
a reproducible false refusal. The effect on tail latency needs another
check separating admission delay from the time spent routing.

## Separate admission from routing

Repeat the [assignment comparison](#return-a-waiting-place-during-assignment)
on 29 December 2026 using only uploads confirmed by HTTP 100. Keep the
same host, three graphs, limits, warmup and 24 clients. Number the
four cases mixed before, mixed after, inventory after and inventory
before. Use the same trial order, exchanging binaries after four
trials. In the mixed case each client runs 64 queries. In the
inventory control, after warmup, send two `info` requests per graph
and require agreement. Each client then sends 256 `info` requests by
POST using the same body. Verify each against its graph's reference.

Measure [time to admission](../measurements.md#measure-time-to-admission)
from the start of the request to HTTP 100, including client and socket
time. The rest covers uploading, decoding, graph access, any routing,
response transfer and verification. The control follows the same path
without a routing search. Take the median of eight runs per case.
The three p95 values come from separate distributions. They do not add.

| Workload | Revision | To HTTP 100 p95 ms | Rest p95 ms | Total p95 ms | Wall s | CPU s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Mixed | `92b1998` | 89.583 | 70.144 | 136.023 | 6.118 | 36.924 | 612.648 |
| Mixed | `ae35f1d` | 89.843 | 70.058 | 133.238 | 6.086 | 36.92 | 608.453 |
| Info | `92b1998` | 2.124 | 1.175 | 3.086 | 0.5 | 1.763 | 573.867 |
| Info | `ae35f1d` | 2.095 | 1.181 | 3.117 | 0.497 | 1.774 | 573.391 |

All 24,576 mixed and 98,304 inventory requests matched. For the mixed
runs the median of the eight paired p95 changes was +2.12 ms to
admission, +1.09 ms afterwards and +0.69 ms overall. The median of
the eight total p95 values fell by 2.79 ms between revisions. The
direction depends on how the trials are paired. Inventory p95 to
admission changed by less than 0.03 ms. These trials do not isolate
a consistent source for the [earlier increase](#return-a-waiting-place-during-assignment).
Keep tracking admission separately on new workloads.

## Check recovery for two hours

On 29–30 December 2026 run four checks on the [same host and
three networks](#match-the-requests-and-resources). Each check uses
one process for 120 cycles. Test `92b1998`, `16cdc15`, `980f483` and
the [standalone command](http-rate.md#check-the-packaged-command)
at `3876443`. The second revision includes
[atomic worker assignment](#return-a-waiting-place-during-assignment)
and other changes. The third handles failure to start an HTTP worker.
All four runs use normal worker startup. Reuse the same graph files.
Disable refresh.
Keep the six workers, six routing threads and 192 connections.
Allow 136 waiting requests and an eight-second queue deadline. Set
two workers and 128 waiting requests per ID.

1. Warm all three inventories. Rotate the target graph each cycle.
   Stop two uploads after HTTP 100. Open 136 more connections to that
   ID and check eight busy replies. Keep querying a second graph.
2. Disconnect alternate waiters. Open another 65 connections. Expect
   one busy reply. Complete one active upload and drop the other.
   Match the remaining replies against single-process stream calls.
   Across the burst, count 129 inventories, six queries to the second
   graph, a final query to the first graph and six health or readiness
   probes.
3. Start four clients per graph and issue four calls per client.
   Alternate direct and confirmed uploads. Draw from the 512 saved
   queries per graph in Python 3.13 permutation order with seeds
   121123, 121124 and 121125. Verify every response.
4. Sample RSS, thread count and open TCP sockets immediately after
   the mixed requests and just before the next cycle, roughly one
   minute after the burst started. After the last idle reading,
   terminate cleanly and check that the server logged no messages.

Each run returned 16,320 matching burst responses, 5,760 matching
mixed responses and 720 successful probes. Each refused the expected
1,080 excess requests. All 7,680 replacement places were available.
Every idle sample showed one thread and the listening socket.

| Revision | CLI bytes | Elapsed s | Paused s | Server CPU s | Peak MiB | First 20 MiB | Last 20 MiB | Final idle MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `92b1998` | 9,912,608 | 11,482.80 | 4,260 | 137.58 | 549.16 | 326.18 | 325.39 | 323.95 |
| `16cdc15` | 9,947,168 | 8,236.55 | 1,022 | 139.88 | 548.44 | 327.06 | 314.85 | 317.55 |
| `980f483` | 10,008,400 | 11,566.49 | 4,340 | 153.42 | 550.95 | 321.90 | 315.05 | 325.78 |
| `3876443` | 8,852,896 | 10,104.51 | 2,892 | 110.81 | 550.30 | 323.99 | 311.62 | 313.62 |

The first and last 20 columns give median post-burst RSS. Peak
and CPU cover the server's lifetime, including loading. Elapsed
uses a monotonic clock after warmup and includes pauses between
cycles while profiling other work. Each run covered just over two
hours outside those pauses. The host also slept and ran other builds.
In the ZIP trial idle RSS fell as low as 5.22 MiB and rose again
after more work. A low idle reading alone cannot show how much
memory the server released.
Use these results to check recovery. They cannot establish a memory
bound, uninterrupted throughput or the effect of a single change.
The [public fixture](#exercise-a-full-queue) exercises queue reuse
without the external networks.

### Repeat on the packaged example

On the same macOS arm64 host, extract the [standalone ZIP](../installation.md#try-the-bundled-cli-example)
at `fc9205c` into an empty folder. Build `demo.viafold` there
using its `README.txt`. Set `D` to that folder's absolute path.
From the matching source checkout use CPython 3.13 and the
[queue check](#exercise-a-full-queue) above.

```sh
uv run --offline --no-project --python 3.13 python -IB scripts/check_graphs.py \
    "$D/viafold" --queued 512 --bursts 24
uv run --offline --no-project --python 3.13 python -B scripts/check_shutdown.py \
    "$D/viafold" "$D/demo.viafold" --rounds 128
```

All 6,144 replacement places were available over 24 bursts. Replacing one
graph changed its service clock. A broken real-time update left the
scheduled journey available. A later cancellation took effect.
During [128 shutdowns](concurrent-routing.md#verify-shutdown-with-pending-uploads),
all 2,048 admitted or waiting matrices matched the serial answers
through the final record. The saved graph stayed byte-identical.
These checks exercise recovery under local load. They do not measure
throughput across a network or simulate an abrupt process failure.

## Share the installed wheel between readers

On 30 December 2026 use the macOS arm64 wheel at `fc9205c` on
the [three rebuilt graphs](independent-graphs.md#match-the-inputs)
above. These format 8 files total 455,491,304 bytes. They differ from
the earlier files used in the [fixed-rate checks](http-rate.md#check-the-packaged-command).
Run CPython 3.13 and free-threaded 3.14. Confirm the latter keeps
the GIL disabled. For each interpreter, first check all 1,536 varied
queries against the earlier single-threaded stream results. Use the
complete JSON records in order, sorting object keys before comparison.

1. Start a fresh [shared service](../python.md#select-independent-graphs)
   for each row below. Use six workers, six routing threads, 48
   connections and 24 waiting places. Allow ten seconds to wait and
   60 seconds to route. Keep the 30-connection Python pool. Start
   cold and check readiness before the first graph load.
2. Concatenate the 512 requests per graph in A, B, C order. Request
   eight threads per search. Shuffle with Python `Random(82605)` and
   repeat the shuffled list twice. Release 24 readers together.
   Reader `i` starts at position `i` and takes every 24th request.
3. At local positions 0, 8, 16 and so on, for a matrix with more
   than one origin, open an extra stream and close it after one row.
   Then issue the assigned request in full. Compare every record.
   Check the graph inventories and close the pool. Check all views,
   retained sockets and active requests after close.

Each row covers 3,072 complete replies and 246 intentional partial
reads. All complete replies matched. The pool had no active requests
or retained connections after close. A client closing a stream does
not prove that a running search stopped immediately.

| CPython | Upload | Listen ms | CPU s | Peak MiB | Wall s | p95 ms | p99 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 3.13.16 | After HTTP 100 | 6.40 | 68.10 | 545.78 | 12.30 | 143.88 | 191.30 |
| 3.13.16 | Direct | 4.86 | 70.70 | 611.31 | 12.72 | 153.68 | 203.51 |
| 3.14.8t | Direct | 11.95 | 68.26 | 571.84 | 12.09 | 150.22 | 201.40 |
| 3.14.8t | After HTTP 100 | 8.69 | 71.99 | 579.41 | 12.84 | 158.79 | 217.44 |

Listen time ends when the server reports its port. CPU and peak RSS
cover its lifetime. Wall time includes the reader work, early closes
and cold loads. Percentiles use nearest rank from each complete call
through verification. They exclude the extra partial reads. These
are single runs in the order shown. Use them to check resource
cleanup and correctness. They cannot establish a speed advantage
for either interpreter or upload strategy.

### Connect independent Python processes

Use the wheel and command ZIP at `fc9205c` on the same host.
Extract the executable into an empty directory and start it with the
same three graph files and server settings as above. Run a second round
with a new server and the same executable. Check all three IDs are cold
before each round. Start eight independent CPython 3.13.16 processes.
Each creates one [HttpGraphs pool](../python.md#select-independent-graphs)
with three connections, three reader threads and a 90-second socket
timeout. Open each pool inside its process. The readers start no
routing processes.

Number processes from zero. Give process `p` readers `3p`, `3p+1` and
`3p+2` from the same shuffled list above. The even processes upload
directly in the first round and wait for permission in the second.
The odd processes run the opposite order. Release all eight processes
after they have prepared their calls. Verify each complete response
without retries and check each pool after closing it.

| Round | Listen ms | Server CPU s | Server peak MiB | Client CPU s | Client peaks MiB | Wall s | p95 ms | p99 ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 532.05 | 68.48 | 564.45 | 2.49 | 37.61–38.11 | 12.49 | 146.70 | 204.96 |
| 2 | 3.23 | 68.77 | 619.64 | 2.38 | 38.36–39.22 | 12.29 | 148.73 | 196.04 |

Each round matched 1,024 complete responses per graph, with 246
additional partial reads across the three graphs. Each process
reached all three IDs and retained no requests or connections after
close. The server still answered all three inventory queries after
the readers exited. All saved graph files kept their original hashes.

Server CPU and peak RSS cover one server process through shutdown.
Client CPU is the sum for the eight Python processes including
startup and input parsing. The range gives the lowest and highest
individual client peaks. These peaks can occur at different times.
Wall time runs from releasing the processes through their exit.
The percentiles cover complete calls through response verification.
This checks shared access from several local programs on one machine.
It does not establish a throughput target for other deployments.

## Verify the integrated preview

Repeat the [24-reader run](#share-the-installed-wheel-between-readers)
and the [eight-process run](#connect-independent-python-processes)
with the wheel and ZIP built locally at [`9e12058`](https://github.com/ToniFdezG/viafold/commit/9e120588bd24f2b0c35c7d197e985af79426f10c).
Use the same macOS arm64 host, graph files, order and limits on
30 December 2026. Both packages contain the same executable as
the local pair at `fc9205c`. Keep the builds separate when checking
archive hashes. Each build has its own dependency inventory timestamp.

| CPython | Upload | Listen ms | CPU s | Peak MiB | Wall s | p95 ms | p99 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 3.13.16 | After HTTP 100 | 5.94 | 68.59 | 611.06 | 12.43 | 152.50 | 215.44 |
| 3.13.16 | Direct | 4.45 | 68.97 | 580.72 | 12.25 | 148.98 | 189.34 |
| 3.14.8t | Direct | 7.90 | 67.14 | 611.16 | 11.90 | 139.37 | 189.44 |
| 3.14.8t | After HTTP 100 | 6.43 | 68.94 | 618.31 | 12.21 | 145.61 | 187.07 |

| Round | Listen ms | Server CPU s | Server peak MiB | Client CPU s | Client peaks MiB | Wall s | p95 ms | p99 ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 183.55 | 69.76 | 533.64 | 2.47 | 37.53–37.95 | 12.51 | 146.36 | 192.36 |
| 2 | 3.26 | 70.08 | 624.05 | 2.40 | 38.34–39.09 | 12.41 | 146.42 | 195.03 |

All 18,432 complete responses agreed with the serial references.
The clients closed another 1,476 partial streams. No client pool
retained active requests or idle sockets after close. The three
saved graphs kept their original hashes. The CLI also passed
the [queue and shutdown checks](#repeat-on-the-packaged-example).

In the eight-process runs, p95 differed by less than 0.1 ms between
rounds while the server's peak RSS differed by over 90 MiB. Measure
memory separately from latency when setting deployment limits.
