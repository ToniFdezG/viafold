# Which requests finish before a deadline?

A caller can limit the work it sends to a shared server. A single
route and a large matrix each occupy one worker. Counting the inputs
of a matrix gives those two requests different weights. Compare
[each limit](../measurements.md#limit-the-work-in-flight-at-the-caller)
against the same scheduled arrivals, including requests that never
reach a worker.

## Keep the offered demand fixed

Run the [three independent graphs](graph-admission.md#match-the-requests-and-resources)
on the same host on 29–30 December 2026. Use the HTTP release executable
from `ae35f1d` (9,928,752 bytes), the three format 8 files (455,491,304
bytes) and the [driver](../../scripts/http_rate.py) at `b9632e1`.
Start a fresh process for each trial. Keep six workers, six routing
threads, 24 shared waiting places, a 100 ms maximum queue wait,
192 connections and no per-ID admission cap. Keep the 60 s query
timeout and the same memory reservations. A separate idle server
remained resident during the measurements. Exclude its resources.

Use the [same shuffle, seed and four trial orders](graph-admission.md#schedule-all-three-graphs)
with cases numbered in the order below. Use 64 client slots and
a 150 ms deadline from scheduled arrival to verified reply. Each
pass contains the same 512 calls per graph. Repeat twice, for 3,072
arrivals per trial.

| Case | What the caller reserves | Limit in flight |
| --- | --- | ---: |
| Queue | A connection slot, with no additional work limit | 64 calls |
| Calls | One per request | 12 calls |
| Endpoints | One per starting point at each requested time | 53 starts |
| Pairs | One per origin and destination pair at each requested time | 405 pairs |

### Derive the limits

Each graph contributes 64 requests of each shape per pass. The
[charging rule](../../scripts/http_work.py) counts repeated points and
times. In the deadline direction the search starts at the destinations.

| Shape | Starts | Pairs |
| --- | ---: | ---: |
| Route by departure | 1 | 1 |
| Route by deadline | 1 | 1 |
| Journey durations by departure | 2 | 6 |
| Journey durations by deadline | 2 | 6 |
| Time matrix | 1 | 32 |
| Time matrix | 4 | 32 |
| Time matrix | 8 | 128 |
| Time matrix | 16 | 64 |

Twelve calls allow twice the worker count. Multiply by the mean
charge of the eight shapes and round up for each weighted limit.
This gives 53 starts at 4.375 per call and 405 pairs at 33.75.
The average charge of the requests actually in flight can differ.
These numbers are test conditions. Input size alone cannot predict
how far a search travels.

### Check the replies

Use the graph ID to select the network and its independent stream
reference. Keep a separate connection per client slot. In this
three-graph test the caller waits for HTTP 100 to time admission
before sending the body. The [single-graph command](../measurements.md#limit-the-work-in-flight-at-the-caller)
sends the body directly. For each trial, verify the first eight
requests per graph concurrently across IDs before the scheduled
arrivals. Repeat those checks afterwards. Verify each response in
full, including its terminal count. Keep late replies. Do not retry.

A reservation lasts from dispatch until collection. A request that
does not fit is skipped immediately. Count a missed deadline for
each skipped, refused or late request. Compute streaks in schedule
order within the stated group. For example, on-time routes between
two missed matrices do not end a run of missed matrices.

## Replay the same mixture throughout each run

Each row combines 12,288 arrivals. Sum counts across the four
trials. For latency and resource use take the median of the four
run metrics. Compute [nearest-rank percentiles](../measurements.md#schedule-arrivals-at-a-fixed-rate)
within each run. The total p95 uses only verified responses. The
on-time fraction includes **all** scheduled arrivals.

All 116,943 replies matched. The server refused 9,220 calls and
the client skipped 21,293 for lack of work capacity. No scheduled
call expired before dispatch or ran out of client slots. All 2,304
additional checks passed.

| Calls/s | Limit | On time | Late | Busy | Work limit | On time % | p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 192 | Queue | 12068 | 172 | 48 | 0 | 98.2 | 120.86 |
| 192 | Calls | 11989 | 106 | 2 | 191 | 97.6 | 94.51 |
| 192 | Endpoints | 11668 | 20 | 0 | 600 | 95 | 74.51 |
| 192 | Pairs | 11737 | 22 | 0 | 529 | 95.5 | 78.83 |
| 288 | Queue | 7977 | 779 | 3532 | 0 | 64.9 | 188.92 |
| 288 | Calls | 8857 | 317 | 1 | 3113 | 72.1 | 122.06 |
| 288 | Endpoints | 10249 | 100 | 5 | 1934 | 83.4 | 94.28 |
| 288 | Pairs | 9718 | 268 | 13 | 2289 | 79.1 | 101.93 |
| 384 | Queue | 6241 | 573 | 5474 | 0 | 50.8 | 184.81 |
| 384 | Calls | 6360 | 271 | 2 | 5655 | 51.8 | 129.71 |
| 384 | Endpoints | 8927 | 72 | 10 | 3279 | 72.6 | 104.6 |
| 384 | Pairs | 8241 | 211 | 133 | 3703 | 67.1 | 110.81 |

At 192 calls/s the shared queue served 98.2% on time. Every caller
limit reduced this fraction, even when p95 fell. At 384 calls/s the
endpoint limit raised the fraction from 50.8% to 72.6%.

### Count rejected routes and late matrices

Each row covers 3,072 routes, 6,144 time matrices and 3,072 journey
duration requests. A busy reply comes from the server. An unsent
request consumes no server slot.

| Calls/s | Limit | Routes on time % | Busy routes | Unsent routes | Matrix on time % | Late matrices | Durations on time % |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 192 | Queue | 99.7 | 10 | 0 | 96.8 | 169 | 99.6 |
| 192 | Calls | 98.5 | 1 | 45 | 96.5 | 105 | 98.7 |
| 192 | Endpoints | 99.3 | 0 | 21 | 91.2 | 20 | 98.1 |
| 192 | Pairs | 100 | 0 | 1 | 91.1 | 22 | 99.9 |
| 288 | Queue | 71.5 | 874 | 0 | 59.2 | 748 | 69.8 |
| 288 | Calls | 74.9 | 1 | 769 | 69.8 | 317 | 73.8 |
| 288 | Endpoints | 98.2 | 2 | 53 | 70.4 | 95 | 94.6 |
| 288 | Pairs | 99.3 | 5 | 15 | 60.5 | 259 | 96 |
| 384 | Queue | 55.1 | 1375 | 0 | 45.8 | 555 | 56.3 |
| 384 | Calls | 53.9 | 0 | 1417 | 49.5 | 269 | 54.2 |
| 384 | Endpoints | 94.9 | 3 | 155 | 53.9 | 69 | 87.9 |
| 384 | Pairs | 96.8 | 52 | 41 | 39.9 | 188 | 91.7 |

At 384 calls/s, limiting calls removed all 1,375 server refusals
for routes but left 1,417 routes unsent. Compared with the shared
queue, the pair limit delivered a larger share of routes on time
and a smaller share of time matrices.

### Check the largest charges

The first three percentages cover all requests on each graph.
The last two groups each contain 1,536 matrices across graphs.
Read each percentage with the longest run of missed deadlines
for that shape within a single trial.

| Calls/s | Limit | A % | B % | C % | 16 starts % | Worst run | 128 pairs % | Worst run |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 192 | Queue | 99.5 | 95.4 | 99.7 | 91.6 | 4 | 96.7 | 3 |
| 192 | Calls | 98.4 | 95.9 | 98.4 | 91.2 | 6 | 98.3 | 2 |
| 192 | Endpoints | 94.9 | 94.8 | 95.2 | 78.8 | 10 | 91.1 | 5 |
| 192 | Pairs | 95.5 | 95.4 | 95.7 | 92.1 | 8 | 79.2 | 5 |
| 288 | Queue | 69.9 | 53.1 | 71.8 | 47.3 | 9 | 49.5 | 10 |
| 288 | Calls | 74.8 | 66.7 | 74.7 | 55.3 | 10 | 75.3 | 4 |
| 288 | Endpoints | 84.1 | 82.2 | 83.9 | 30.9 | 38 | 67.4 | 16 |
| 288 | Pairs | 80.7 | 75 | 81.6 | 45.3 | 13 | 32.3 | 33 |
| 384 | Queue | 55.6 | 41.8 | 54.9 | 37.6 | 18 | 38.8 | 16 |
| 384 | Calls | 53.2 | 48.7 | 53.4 | 36.1 | 13 | 52.1 | 14 |
| 384 | Endpoints | 73.8 | 71.2 | 72.9 | 8.3 | 156 | 41.1 | 22 |
| 384 | Pairs | 68.6 | 64.2 | 68.5 | 23.8 | 38 | 10.5 | 232 |

At 384 calls/s the endpoint limit left 156 consecutive 16-start
matrices without a timely result. The pair limit did the same for
232 consecutive 128-pair matrices. Neither case ran out of client
slots. A smaller request can repeatedly fit in the remaining
capacity while a larger one is skipped.

### Compare resources

Measure launch to listening and launch through the initial checks
separately. Wall time starts at the first scheduled arrival and
ends when the last response is collected. Compute server CPU and
peak RSS over the whole process, including startup and recovery.
Admission p95 covers the time from the start of each successful
request until the client receives HTTP 100.

| Calls/s | Limit | Listen ms | Prepared ms | Wall s | CPU s | Peak MiB | Admission p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 192 | Queue | 3.38 | 936.21 | 16.05 | 77.98 | 608.55 | 68.9 |
| 192 | Calls | 3.34 | 939.37 | 16.04 | 75.12 | 605.3 | 22.75 |
| 192 | Endpoints | 3.2 | 937.16 | 16.03 | 65.02 | 604.65 | 2.87 |
| 192 | Pairs | 3.3 | 970.91 | 16.04 | 69.94 | 602.18 | 5.2 |
| 288 | Queue | 3.31 | 955.74 | 10.8 | 65.13 | 614.14 | 99.51 |
| 288 | Calls | 3.23 | 953.45 | 10.72 | 65.13 | 613.99 | 42.07 |
| 288 | Endpoints | 3.34 | 953.89 | 10.73 | 62.9 | 606.22 | 45.01 |
| 288 | Pairs | 3.43 | 963.54 | 10.73 | 63.76 | 609.74 | 48.62 |
| 384 | Queue | 3.35 | 935.53 | 8.14 | 49.64 | 613.51 | 99.5 |
| 384 | Calls | 3.68 | 971.16 | 8.08 | 49.34 | 619.62 | 46.11 |
| 384 | Endpoints | 3.39 | 934.01 | 8.07 | 49.32 | 610 | 68.58 |
| 384 | Pairs | 3.34 | 980.85 | 8.08 | 49.53 | 608.35 | 76.09 |

At 384 calls/s all four cases used about 49 CPU seconds. They
completed different sets of requests. A lower peak or CPU total
here cannot establish a saving on equal work.

## Alternate the matrix share

Repeat the 288 calls/s tests. Use the same seed and trial order.
In each pass, shuffle a graph's 512 indices. Preserve the shuffled
order while separating time matrices from other calls. Take the
first 192 matrices and the first 64 other calls for one half. Use
the remaining requests for the other. Shuffle the matrix-heavy half
first, then the other half. Repeat for the next graph. Start with
the heavy half in odd trials and the light half in even trials.
Interleave IDs as before. Each half has 768 arrivals across graphs.
There are four halves per trial.

Across the 49,152 arrivals, all 40,503 returned results matched and
39,413 arrived on time. The server refused 2,503 requests and the
caller skipped 6,146. All 768 additional checks passed.

| Limit | On time % | Matrix-heavy % | Other half % | Routes % | 16 starts % | Worst run | 128 pairs % | Worst run |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Queue | 74.4 | 58.3 | 90.5 | 87.4 | 48.8 | 12 | 54.4 | 11 |
| Calls | 77.4 | 62 | 92.7 | 87.3 | 54.8 | 12 | 73.6 | 9 |
| Endpoints | 85.9 | 75.8 | 95.9 | 98.6 | 40 | 24 | 72.6 | 7 |
| Pairs | 83.1 | 70.4 | 95.9 | 99.9 | 60 | 14 | 38.1 | 38 |

| Limit | Busy routes | Unsent routes | Late matrices | Busy matrices | Unsent matrices | Wall s | CPU s | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Queue | 388 | 0 | 637 | 1671 | 0 | 10.79 | 64.98 | 615.68 |
| Calls | 0 | 390 | 272 | 4 | 1688 | 10.73 | 63.63 | 616.38 |
| Endpoints | 1 | 41 | 45 | 1 | 1552 | 10.7 | 60.4 | 608.77 |
| Pairs | 0 | 2 | 117 | 1 | 1907 | 10.72 | 62.13 | 611.89 |

The overall ranking hid losses on the most expensive shape under
each weighting rule. For example, limiting pairs raised the share
of timely routes from 87.4% to 99.9%. For 128-pair matrices that
share fell from 54.4% to 38.1%.

## Choose a limit for a workload

First replay the shared queue at the expected rate. For any proposed
limit, check each graph and operation against its own deadline.
Include the shapes charged the most under that rule. A count of
points or pairs omits street density, walking range, timetable and
cache state. None of the tested limits guarantees a turn for a large
request. The caller policies are optional measurements. They do
not change server defaults.
