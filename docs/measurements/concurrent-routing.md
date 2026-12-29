# Sharing routing threads

Measure a service that receives several matrices at once. The
[operator guide](../http.md#capacity-and-privacy) covers admission
and the [Rust guide](../installation.md#share-routing-threads)
covers embedded calls. See the [reservation tests](../../tests/support/parallelism.rs)
for the scheduling rules and the [loopback test](../../scripts/check_http.py)
for refusals before an upload completes.

## Workload

On 29 December 2026 use Rust 1.97.1, Python 3.13, macOS ARM64, ten
logical CPUs and 24 GiB. Keep the same [three graphs](../measurements.md#compare-compact-journey-rows)
throughout. They occupy 50.0, 168.3 and 216.1 MiB. Compile the release
CLI with HTTP and without file exports before starting each comparison.

Use the first 48 pairs of the [paired workload](paired-itineraries.md)
on each network. Split the pairs into six groups of eight. Each call
uses the eight origins and eight destinations in one group, including
the off-diagonal cells. Use the first six corresponding service clocks
from the [HTTP panel](../measurements.md#concurrent-requests-across-networks).
Request eight threads per call, seed 91, three rides, a 20-minute walk
limit, 4.5 km/h and a two-hour trip limit.

| Calls per pass | Operation | Report |
| ---: | --- | --- |
| 4 | `matrix` | One departure and one median in minutes |
| 1 | `journey_durations` | Elapsed seconds for a departure |
| 1 | `journey_durations` | Elapsed seconds for a latest feasible departure |

Allow estimated service on the detailed calls and keep the status of
each cell. Before comparing performance, run all six calls through
the stream interface with eight threads on the earlier release
and one on the candidate. Verify every response byte. The 1,152
positions include 40 nulls on A, none on B and 17 on C.

Use [the HTTP workload driver](../measurements.md#exercise-excess-demand)
to repeat the six calls on a fresh process for every observation.
Verify the ordered replies against both the initial serial pass and
the original release. Keep the number of clients fixed through a group
and alternate which binary runs first. Report the median of each
column. CPU and peak RSS cover the whole server process, including
startup, the reference and the warm requests. Warm wall time covers all
clients together. Each process computes its own nearest-rank percentiles
from completed end-to-end requests. Keep the raw inputs and results
outside the repository.

## Divide the extra workers

Compare `f7d92f5` (9,524,656 bytes) with `abc8c6d` (9,522,592 bytes).
Keep the total at ten routing threads in both versions. Admit one
request per client. On the first version a single matrix can claim
every available extra worker. The second version divides the remaining
extras over the remaining callers.

Use six process pairs and 16 warm passes per process. Discard a separate
run interrupted by host sleep. All 6,912 warm requests and 432 serial
requests matched. No retries were enabled.

| Graph | Clients | CPU s | Peak MiB | Warm s | Requests/s | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 4 | 2.758 → 2.965 | 131.9 → 133.6 | 0.416 → 0.355 | 230.9 → 270.8 | 54.38 → 36.38 | 76.23 → 46.71 |
| A | 8 | 2.411 → 2.455 | 133.8 → 130.6 | 0.284 → 0.269 | 338.2 → 356.4 | 61.93 → 60.18 | 72.45 → 73.31 |
| B | 4 | 12.707 → 13.345 | 382.2 → 381.8 | 2.157 → 1.754 | 44.5 → 54.7 | 185.19 → 116.66 | 227.40 → 140.59 |
| B | 8 | 13.229 → 13.298 | 382.1 → 381.6 | 1.667 → 1.612 | 57.6 → 59.6 | 249.21 → 240.94 | 283.63 → 283.90 |
| C | 4 | 7.821 → 7.933 | 437.4 → 434.6 | 1.086 → 0.873 | 88.4 → 110.0 | 147.63 → 98.16 | 191.99 → 116.55 |
| C | 8 | 7.032 → 6.951 | 412.4 → 410.4 | 0.716 → 0.697 | 134.1 → 137.7 | 202.40 → 189.72 | 224.10 → 227.37 |

With four clients the more even split reduced p95 and p99 on all three
graphs. It also used more CPU. On B the median request rose from
37.89 to 58.10 ms while the slowest requests improved. With eight
clients, p99 rose by up to 3.27 ms. One pass contains only six
different requests. The values above describe this mixture.

A single query on a server configured for four workers cannot take
all ten threads. On B the initial six sequential calls took 199.2 ms
before the split and 254.8 ms afterwards. Choose fewer admitted calls
when most matrices will arrive one at a time.

## Compare the server defaults

Compare the earlier release at `9dc0d02` (9,420,016 bytes) with
`abc8c6d` using six new pairs, 32 warm passes and one, four or
eight clients. Keep one slot per client. Leave `--routing-threads`
unspecified. The first server allows each query to request its full
complement independently. The second uses up to eight routing threads
at one slot and ten in total at four or eight slots.

Every process handled six serial and 192 warm requests. Verify
21,384 replies across 108 processes before comparing resource use.
Include startup and the cost of serving the six serial calls separately.
A service configured for eight simultaneous callers reserves most
of its routing capacity for potential peers even when just one
request is active.

| Graph | Clients | CPU s | Peak MiB | Warm s | Requests/s | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 6.293 → 6.180 | 117.8 → 118.4 | 1.291 → 1.275 | 148.7 → 150.6 | 15.27 → 15.25 | 15.49 → 16.29 |
| A | 4 | 6.494 → 5.996 | 149.9 → 133.7 | 0.725 → 0.738 | 264.8 → 260.1 | 38.30 → 40.39 | 46.86 → 49.98 |
| A | 8 | 5.892 → 5.016 | 164.3 → 136.7 | 0.618 → 0.574 | 310.5 → 335.1 | 58.99 → 65.16 | 84.48 → 85.72 |
| B | 1 | 26.229 → 26.049 | 343.1 → 344.7 | 5.089 → 4.995 | 37.7 → 38.4 | 42.96 → 42.62 | 50.33 → 46.05 |
| B | 4 | 28.821 → 26.836 | 481.1 → 381.6 | 3.466 → 3.599 | 55.4 → 53.3 | 127.59 → 124.50 | 158.25 → 151.06 |
| B | 8 | 28.819 → 27.360 | 541.0 → 384.4 | 3.444 → 3.513 | 55.7 → 54.7 | 276.24 → 268.05 | 343.55 → 322.45 |
| C | 1 | 17.583 → 17.670 | 401.3 → 401.9 | 3.380 → 3.387 | 56.8 → 56.7 | 46.18 → 46.28 | 46.93 → 47.36 |
| C | 4 | 19.212 → 15.801 | 522.3 → 439.0 | 2.198 → 2.011 | 87.4 → 95.5 | 122.26 → 111.40 | 159.15 → 135.38 |
| C | 8 | 18.881 → 13.803 | 647.8 → 414.7 | 2.095 → 1.599 | 91.7 → 120.0 | 257.53 → 212.63 | 332.48 → 248.63 |

| Graph | Clients | Launch ms | Serial pass ms | Warm p50 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 1 | 47.6 → 46.0 | 78.1 → 77.8 | 3.69 → 3.67 |
| A | 4 | 51.8 → 53.0 | 84.4 → 114.7 | 8.62 → 8.68 |
| A | 8 | 55.7 → 54.2 | 85.4 → 130.5 | 18.80 → 14.26 |
| B | 1 | 157.6 → 153.1 | 185.1 → 182.8 | 23.48 → 22.93 |
| B | 4 | 147.2 → 164.6 | 167.8 → 259.9 | 63.75 → 60.95 |
| B | 8 | 158.7 → 172.1 | 170.5 → 338.3 | 124.67 → 118.88 |
| C | 1 | 185.1 → 181.8 | 905.5 → 900.8 | 7.57 → 7.47 |
| C | 4 | 203.3 → 199.6 | 913.1 → 913.3 | 26.36 → 15.05 |
| C | 8 | 207.2 → 205.3 | 925.5 → 951.4 | 36.47 → 20.16 |

Compute the candidate-to-baseline ratio within each pair, then take
the median of those ratios. With eight callers, CPU fell 15.2%, 5.4%
and 27.5% on A, B and C respectively. Peak RSS fell 18.2%, 28.6%
and 35.3%. The median of ratios can differ from a ratio of column
medians.

The warm p95 on A rose by 7.7% with four clients and 10.2% with eight.
On B throughput fell by 3.9% and 2.0% respectively while the first
pass cost more. On C with eight clients, throughput rose by 29.7% and
p95 fell by 19%. At one client, the peak increased slightly on every
network. There is no universal latency improvement.

## Send twice as many clients as slots

Repeat the default comparison with 16 clients, eight admitted requests,
four pairs per network, 32 passes per process and at most 100 retries per
warm request. Both versions use the same retry protocol. Include waiting
and reconnecting. All 4,608 warm responses and 144 serial replies matched.

| Graph | CPU s | Peak MiB | Warm s | Requests/s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 5.865 → 5.065 | 177.2 → 137.5 | 0.611 → 0.634 | 314.4 → 303.4 | 26.46 → 15.12 | 111.81 → 86.09 | 287.72 → 304.00 |
| B | 29.026 → 27.638 | 571.0 → 398.6 | 3.497 → 3.602 | 54.9 → 53.3 | 131.85 → 134.90 | 783.72 → 918.63 | 2140.17 → 1740.58 |
| C | 19.539 → 14.390 | 570.5 → 412.8 | 2.230 → 1.821 | 86.1 → 105.6 | 59.90 → 29.01 | 473.80 → 349.86 | 1214.97 → 774.86 |

Count admission refusals separately across the four runs per version.
For example, B required 768 + 1,696 attempts to finish the 768
requests on the second version.

| Graph | Warm completions per version | Refused attempts |
| --- | ---: | ---: |
| A | 768 | 640 → 490 |
| B | 768 | 1436 → 1696 |
| C | 768 | 1096 → 894 |

Under excess demand the peak fell across all three workloads. The
warm p95 rose on B and p99 rose on A. The 16 clients made progress
with bounded retries. The test does not imply a bound on total client
latency.

## Observe the process

On B repeat the six calls from four clients with four passes per
client, then eight clients with three passes per client. Verify
the 96 and 144 warm replies in each configuration against their
original digests. Leave realtime refresh off. In a separate process,
sample the server's thread count with `ps -M` on macOS, with a 5 ms
delay between calls. Include the event loop, blocking workers and any
temporary routing workers. This observer can disturb timings. Use these
runs only for thread counts.

| Clients | Server | Observations | Median threads | Highest observed |
| ---: | --- | ---: | ---: | ---: |
| 4 | Previous | 37 | 13 | 26 |
| 4 | Shared default | 84 | 9 | 11 |
| 4 | Four total | 225 | 5 | 5 |
| 8 | Previous | 67 | 24 | 41 |
| 8 | Shared default | 120 | 11 | 11 |
| 8 | Eight total | 110 | 9 | 9 |

All six processes had one thread before the first request. Sampling
can miss a short-lived thread. The scheduling bound follows from the
[scoped jobs and reservation rules](../../ARCHITECTURE.md#parallel-jobs).
It does not cover the event loop or optional realtime refresh.

## Hold one waiting request per worker

At `68d4d70` (9,519,232 bytes), repeat the [excess demand workload](#send-twice-as-many-clients-as-slots)
with the same binary on both sides. Compare immediate refusal with a
[one-second admission timeout](../http.md#absorb-a-short-burst).
Keep eight workers across 16 or 32 clients. With the queue enabled
eight requests can wait in addition to the eight active requests.
Both runs allow up to 100 retries after an explicit refusal. The
request sequence, graphs and host are unchanged. Use four pairs and
32 warm passes per process. All 9,216 warm requests and 288 serial
replies matched.

| Graph | Clients | CPU s | Peak MiB | Warm s | Requests/s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 16 | 5.255 → 4.762 | 132.8 → 135.6 | 0.674 → 0.527 | 286.9 → 364.4 | 15.27 → 31.83 | 106.28 → 90.19 | 337.17 → 107.33 |
| A | 32 | 5.023 → 4.976 | 131.4 → 132.6 | 0.604 → 0.580 | 317.9 → 331.4 | 17.02 → 32.72 | 281.39 → 251.79 | 476.09 → 383.14 |
| B | 16 | 27.052 → 27.564 | 388.4 → 388.6 | 3.466 → 3.393 | 55.4 → 56.6 | 130.05 → 262.64 | 754.06 → 435.48 | 1684.77 → 496.82 |
| B | 32 | 27.782 → 27.725 | 394.5 → 406.8 | 3.593 → 3.551 | 53.4 → 54.1 | 145.55 → 277.02 | 1866.46 → 1612.30 | 2841.51 → 2482.65 |
| C | 16 | 14.709 → 14.096 | 404.8 → 395.0 | 1.735 → 1.599 | 110.7 → 120.1 | 26.27 → 88.49 | 324.53 → 314.14 | 872.73 → 415.57 |
| C | 32 | 14.234 → 14.313 | 398.5 → 384.6 | 1.691 → 1.646 | 113.6 → 116.7 | 42.75 → 98.72 | 721.14 → 718.83 | 1187.48 → 921.76 |

Each graph and client group completed 768 warm requests per setting.
Count additional refused attempts across all four runs per setting.

| Graph | Clients | Refused attempts |
| --- | ---: | ---: |
| A | 16 | 493 → 0 |
| A | 32 | 1225 → 721 |
| B | 16 | 1519 → 0 |
| B | 32 | 4092 → 2684 |
| C | 16 | 828 → 0 |
| C | 32 | 2108 → 1201 |

With 16 clients the waiting slots absorbed every burst. With 32 clients
refusals fell from 7,425 to 4,606 across the three graphs. The p99
fell in every group, while the median rose in every group. CPU and
memory moved in both directions. On B with 32 clients peak RSS rose
by 12.3 MiB. On C at the same concurrency it fell by 13.9 MiB.

Waiting is opt-in. Prefer immediate refusal when a caller can defer
work or has a short deadline. Consider a queue for bounded bursts
when reducing retries and slow completions matters more than the
median. Do not expect this setting to absorb a sustained excess
arrival rate.

## Read calendars during a replacement

Compare `68d4d70` (9,519,232 bytes) with `9fd588a` (9,541,280
bytes). Use the same host, graphs and HTTP release settings as the
[concurrency panel](#workload). Select the first four routes of the
[fixed-speed panel](../measurements.md#concurrent-requests-across-networks).
Keep both departures and arrival deadlines. Enable `adjacent_days` and
`extended_hours`. Repeat the four calls with 86,400 additional elapsed
seconds. That exercises both ordinary and extended horizons.

- **One anchor** uses the original date for all eight calls.
- **Alternating** moves calls 2, 4, 6 and 8 to the following date.
- **One different date** inserts the second call of the alternating
  workload between the two groups of four on the original date.

Run four alternating process pairs per graph, group and client count.
Use [the comparison driver](../../scripts/compare_http.py) with
`--clients 1 4 --passes 4 --repeats 4`. Start each process with one
serial pass. Each warm client rotates its starting request. The
6,000 responses including 1,200 serial replies matched. CPU and peak
RSS cover the process. Time and latency cover the warm passes.
Each value is the median of four processes.

### Alternating anchors

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.607 → 0.612 | 82.6 → 82.5 | 0.468 → 0.468 | 12.71 → 12.67 | 19.84 → 19.79 |
| A | 4 | 0.909 → 0.947 | 97.0 → 99.0 | 0.193 → 0.192 | 21.67 → 21.42 | 32.26 → 31.73 |
| B | 1 | 1.890 → 1.890 | 310.1 → 310.4 | 1.452 → 1.455 | 45.14 → 45.27 | 52.52 → 52.47 |
| B | 4 | 2.432 → 2.494 | 310.3 → 310.6 | 0.557 → 0.555 | 64.99 → 65.69 | 83.86 → 80.41 |
| C | 1 | 1.355 → 1.353 | 282.8 → 283.0 | 0.627 → 0.629 | 16.54 → 16.57 | 37.03 → 36.93 |
| C | 4 | 1.612 → 1.621 | 306.5 → 304.4 | 0.211 → 0.211 | 21.83 → 24.30 | 48.42 → 48.66 |

### One anchor

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.138 → 0.140 | 79.7 → 79.6 | 0.046 → 0.045 | 1.23 → 1.23 | 2.27 → 2.28 |
| A | 4 | 0.143 → 0.143 | 80.5 → 80.4 | 0.013 → 0.013 | 1.31 → 1.29 | 2.47 → 2.37 |
| B | 1 | 0.608 → 0.606 | 306.9 → 307.0 | 0.359 → 0.358 | 9.78 → 9.76 | 15.62 → 15.52 |
| B | 4 | 0.751 → 0.752 | 310.8 → 310.7 | 0.115 → 0.117 | 12.95 → 13.16 | 20.36 → 21.00 |
| C | 1 | 0.809 → 0.775 | 283.0 → 282.6 | 0.118 → 0.113 | 3.58 → 3.58 | 7.07 → 6.74 |
| C | 4 | 0.822 → 0.826 | 284.5 → 284.3 | 0.035 → 0.034 | 3.79 → 3.88 | 9.36 → 9.34 |

### One different date

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.339 → 0.341 | 79.9 → 79.8 | 0.235 → 0.237 | 4.34 → 4.33 | 23.25 → 23.56 |
| A | 4 | 0.672 → 0.689 | 96.0 → 97.0 | 0.137 → 0.143 | 8.18 → 8.29 | 36.07 → 35.91 |
| B | 1 | 1.103 → 1.020 | 303.0 → 303.0 | 0.788 → 0.733 | 14.32 → 13.28 | 55.62 → 50.61 |
| B | 4 | 1.810 → 1.666 | 335.2 → 333.4 | 0.390 → 0.337 | 26.63 → 22.20 | 88.89 → 84.41 |
| C | 1 | 1.174 → 1.179 | 282.8 → 282.9 | 0.462 → 0.462 | 6.56 → 6.79 | 36.63 → 36.01 |
| C | 4 | 1.335 → 1.395 | 304.2 → 310.5 | 0.143 → 0.158 | 10.04 → 10.49 | 45.62 → 47.49 |

The [controlled interleavings](../../tests/support/calendar.rs) verify
that a reader of the current date and a cancelled waiter can both leave
before a different date is ready. This comparison does not establish a
general speedup. At four clients with one different date the warm time
fell on B and rose on A and C. Peak RSS increased by 6.3 MiB on C.
Alternating anchors can still force frequent replacements. Check the
date mix and concurrent service index preparation before increasing
cache capacity.

## Limit accepted connections

Use [the socket settings](../http.md#limit-connections) to bound
transport resources separately from queries. On 29 December 2026,
compare `cf7bba1` with `4799015` on the [same host](#workload).
The HTTP release executables were 9,567,008 and 9,562,688 bytes.

### Occupy connections without occupying workers

Build the [demo graph](../../scripts/demo). Start each server with
four workers. Set `--max-connections 4 --connection-timeout-s 5`
on the new server. Complete a health request on four persistent
connections and begin another header on each. Send only the request
line from another 64 clients. Wait 100 ms and count the server's TCP
descriptors with `lsof`. Finish the 64 headers, requesting connection
closure. Check for responses over the next 100 ms. Close the first four
sockets, read all 64 replies and test one fresh connection.

Over 16 rounds the earlier server held 69 descriptors at each sample,
including the listener. Every round returned at least one early reply.
With the limit it held five. No early reply arrived. All 1,024 requests
completed on each server and one listener remained after the last round.
This measures accepted sockets. The operating system still holds a
finite listen queue. See the [single-connection check](../../scripts/check_http.py)
for recovery after a header timeout.

### Run all query types

Use the [HTTP driver](../measurements.md#compare-one-client-with-four)
on the same demo with the 32 [protocol examples](../protocol.md)
and one empty service band. Send 64 passes per process with 1, 4, 8,
16, 32 and 64 clients. Set workers to the smaller of the client count
and eight. Use a one-second queue and up to 100 retries of explicit
busy responses on the multi-client runs. Leave the connection limits
at their defaults. Compare all replies with the single-client run.

All 12,870 responses agreed, including the first 33 per process.
The 32- and 64-client groups needed 15 and 501 additional attempts
respectively. Smaller groups saw no busy responses. This single run
checks response integrity. The number of refusals depends on scheduling.

### Compare transport costs

Use the 24 [fixed-speed journeys](../measurements.md#concurrent-requests-across-networks).
Alternate server order for six pairs with each client count. Use one
worker per client and one routing thread per request. Disable
queueing and retries. Run one serial pass and 24 warm passes on each
fresh process. Use the default connection limits. All 64,800 responses
matched. The table shows medians. CPU and peak RSS include startup
and the serial pass. The last three columns use warm requests only.

| Graph | Clients | Server CPU s | Peak MiB | Wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.948 → 0.962 | 76.8 → 76.8 | 0.846 → 0.853 | 0.90 → 0.91 | 5.10 → 5.19 |
| A | 4 | 1.955 → 1.975 | 95.3 → 96.0 | 0.461 → 0.465 | 1.74 → 1.73 | 9.18 → 9.36 |
| A | 8 | 2.663 → 2.664 | 111.8 → 110.8 | 0.354 → 0.354 | 2.75 → 2.74 | 15.18 → 15.24 |
| B | 1 | 3.386 → 3.395 | 256.6 → 256.4 | 3.218 → 3.214 | 5.10 → 5.33 | 11.80 → 11.75 |
| B | 4 | 5.706 → 5.645 | 269.9 → 270.3 | 1.464 → 1.442 | 10.35 → 10.15 | 21.12 → 21.15 |
| B | 8 | 6.774 → 6.782 | 277.0 → 275.6 | 0.948 → 0.951 | 12.30 → 12.19 | 26.60 → 26.98 |
| C | 1 | 1.543 → 1.528 | 274.2 → 274.2 | 0.830 → 0.824 | 1.11 → 1.09 | 4.43 → 4.40 |
| C | 4 | 2.039 → 2.032 | 279.7 → 280.9 | 0.335 → 0.332 | 1.62 → 1.62 | 6.49 → 6.40 |
| C | 8 | 2.333 → 2.305 | 291.1 → 292.2 | 0.236 → 0.234 | 2.38 → 2.37 | 7.90 → 7.84 |

Median changes within pairs ranged from −2.2% to +3.0% for CPU,
−0.7% to +1.6% for peak RSS and −1.2% to +2.3% for p95. The largest
paired p95 increase was on A with four clients. On B with eight,
p95 rose by 1.6% and CPU changed by less than 0.1%. These requests
fit below the new connection limit. They measure its cost on ordinary
connections and cannot establish throughput at saturation.

Launch includes graph loading. The serial column covers all 24 initial
calls. The warm p99 includes client transport and validation.

| Graph | Clients | Launch ms | Serial ms | Warm p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 1 | 24.3 → 24.5 | 149.7 → 152.1 | 7.07 → 7.20 |
| A | 4 | 39.2 → 39.7 | 232.4 → 234.8 | 28.53 → 28.50 |
| A | 8 | 44.6 → 45.6 | 248.0 → 250.4 | 43.97 → 42.97 |
| B | 1 | 94.0 → 89.4 | 264.9 → 270.9 | 14.27 → 14.96 |
| B | 4 | 147.5 → 148.7 | 338.7 → 341.1 | 26.87 → 25.88 |
| B | 8 | 163.8 → 164.2 | 340.1 → 341.6 | 32.81 → 33.21 |
| C | 1 | 114.9 → 109.1 | 688.1 → 661.8 | 4.77 → 4.85 |
| C | 4 | 149.8 → 153.9 | 742.4 → 740.7 | 8.97 → 8.98 |
| C | 8 | 164.2 → 159.8 | 750.2 → 735.2 | 13.54 → 13.66 |

### Verify shutdown with pending uploads

Use the [transfer fixture](../first-journey.md) on Linux or macOS.
From the checkout run the check with the same executable and graph.

```sh
uv run --no-project --python 3.13 python -B scripts/check_shutdown.py \
  "$(command -v viafold)" "$D/example.viafold" --rounds 32
```

The [test](../../scripts/check_shutdown.py) starts a separate server
for each round and alternates SIGTERM and SIGINT. It holds eight
uploads after receiving permission to send their bodies. Eight more
wait for a worker. One further upload must be refused.
A readiness probe still succeeds. The test also holds 16 idle sockets,
16 incomplete second headers and eight incomplete first headers.

After the signal, the probe and idle or incomplete connections close.
Complete all 16 uploads and check every response byte, including the
terminal row count, against the same matrix through `stream`. Require a
successful process exit with no messages after the listening address.
Check the [expired shutdown deadline](../../scripts/check_http.py)
separately. A blocked request then produces a fixed diagnostic and a
nonzero exit.
