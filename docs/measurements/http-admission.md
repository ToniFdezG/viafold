# Choosing how many HTTP requests may wait

When requests arrive while all workers are busy, a short queue can
make the longest waits much shorter. It can also make the typical
request slower. Choose capacity against caller deadlines and peak
demand. A [full queue](../http.md#absorb-a-short-burst) still returns
a refusal. No waiting is enabled by default.

Use the [same machine, graphs and six requests](concurrent-routing.md#workload) on
29 December 2026. Run `2e74c9b` (9,696,768 bytes) for both sides.
Repeat the [overload test](matrix-clocks.md#send-more-requests-than-workers)
with eight workers, eight routing threads, a one-second wait per
attempt and up to 100 retries after an explicit refusal. Keep 128
connection slots. Run 64 passes per process with six alternating pairs
for each graph and client count. Each client waits for its response
before sending the next request. The arrival rate therefore depends
on how quickly the service answers.

## Compare eight and 24 waiting places

Use [the single-binary driver](../measurements.md#compare-a-bounded-wait-with-immediate-refusal)
with `--queue-timeout-ms 1000 --max-queued 8 --passes 64 --retry-busy 100 --by-operation`.
Keep the number of workers and routing threads at eight. Repeat with
`--max-queued 24` and the same serial reference.

The stream CLI in `2c6d5c6` and `2e74c9b` gave identical responses
on each graph. The 27,648 warm HTTP responses and 432 serial
responses also matched, including the stream terminators. The first
number uses eight waiting places, the second uses 24. Sum busy
responses across runs, including repeated refusals for one request.
Other columns show the median of six process measurements.

| Graph | Clients | Refusals | CPU s | Peak MiB | Warm s |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 16 | 0 → 0 | 6.44 → 6.48 | 95.6 → 95.9 | 0.871 → 0.834 |
| A | 32 | 1,691 → 0 | 6.77 → 6.50 | 95.5 → 95.9 | 0.951 → 0.871 |
| B | 16 | 0 → 0 | 31.88 → 32.24 | 320.7 → 317.5 | 4.101 → 4.106 |
| B | 32 | 5,148 → 0 | 33.47 → 32.96 | 322.5 → 322.0 | 4.525 → 4.165 |
| C | 16 | 0 → 0 | 17.97 → 18.37 | 293.6 → 292.0 | 2.233 → 2.395 |
| C | 32 | 2,866 → 0 | 18.49 → 18.21 | 292.7 → 292.7 | 2.414 → 2.239 |

| Graph | Clients | Listen ms | First six ms | Warm requests/s |
| --- | ---: | ---: | ---: | ---: |
| A | 16 | 27.2 → 26.5 | 117.7 → 113.4 | 440.9 → 460.3 |
| A | 32 | 28.1 → 30.3 | 117.3 → 116.8 | 403.8 → 440.8 |
| B | 16 | 86.5 → 84.9 | 335.9 → 333.2 | 93.6 → 93.5 |
| B | 32 | 87.1 → 85.9 | 340.1 → 348.4 | 84.9 → 92.2 |
| C | 16 | 120.9 → 118.2 | 974.3 → 940.7 | 172.0 → 160.8 |
| C | 32 | 116.9 → 112.6 | 939.4 → 919.6 | 159.1 → 171.5 |

Overall latencies include all attempts and backoff. Each process
contributes one nearest-rank value per percentile.

| Graph | Clients | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 16 | 27.6 → 27.6 | 64.7 → 60.1 | 77.6 → 75.3 |
| A | 32 | 30.4 → 67.7 | 85.4 → 108.2 | 545.4 → 121.2 |
| B | 16 | 155.4 → 160.1 | 234.9 → 237.3 | 257.1 → 264.3 |
| B | 32 | 167.5 → 336.4 | 970.7 → 414.9 | 2445.2 → 442.7 |
| C | 16 | 62.9 → 69.4 | 204.2 → 221.2 | 243.3 → 273.9 |
| C | 32 | 74.6 → 172.9 | 415.0 → 291.5 | 1253.0 → 326.1 |

Median changes within process pairs can differ from changes between
column medians.

| Graph | Clients | CPU | Peak RSS | Warm time | p50 | p95 | p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 16 | +0.6% | +0.5% | +1.6% | −2.9% | +0.8% | +2.9% |
| A | 32 | −4.8% | +0.3% | −8.3% | +117.0% | +16.2% | −78.6% |
| B | 16 | +0.9% | −0.8% | +0.4% | +1.9% | +1.1% | +1.1% |
| B | 32 | −0.5% | −0.7% | −6.8% | +101.0% | −56.5% | −81.6% |
| C | 16 | +0.2% | −0.5% | +6.2% | +14.4% | +16.6% | +15.7% |
| C | 32 | +1.3% | 0.0% | −5.5% | +128.6% | −27.5% | −73.5% |

At 32 clients, removing 9,705 refusals reduced p99 in every group.
The median response took roughly twice as long. CPU and memory
changed much less than tail latency. On A the overall p95 rose
even though p95 fell within each operation. Individual percentiles
cannot be averaged to recover a mixed percentile.

Each run below has 256 matrices, 64 journey duration tables for a
departure and 64 tables for an arrival deadline. At this sample
size the per-run p99 for each journey direction is its maximum.

| Graph | Operation at 32 clients | Refusals | p50 ms | p95 ms | p99 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| A | Matrix | 1,108 → 0 | 26.1 → 64.5 | 204.0 → 85.0 | 522.2 → 90.5 |
| A | Depart | 310 → 0 | 59.0 → 93.6 | 177.3 → 120.5 | 653.9 → 130.3 |
| A | Arrive | 273 → 0 | 52.2 → 71.5 | 129.2 → 106.5 | 495.8 → 119.3 |
| B | Matrix | 3,481 → 0 | 157.7 → 326.1 | 849.1 → 367.9 | 2413.9 → 385.4 |
| B | Depart | 937 → 0 | 231.9 → 394.8 | 408.1 → 442.7 | 3066.5 → 467.5 |
| B | Arrive | 730 → 0 | 178.4 → 341.6 | 304.1 → 392.9 | 2312.7 → 410.9 |
| C | Matrix | 1,991 → 0 | 53.5 → 149.8 | 508.7 → 207.0 | 1238.0 → 222.6 |
| C | Depart | 440 → 0 | 125.1 → 211.5 | 283.8 → 288.1 | 1252.4 → 300.6 |
| C | Arrive | 435 → 0 | 178.9 → 278.5 | 260.4 → 326.1 | 1370.2 → 348.3 |

## Repeat the two p95 increases

Repeat A at 32 clients and C at 16 clients with ten alternating
pairs each after adding the optional [admission probe](../measurements.md#measure-time-to-admission)
in `9fd7450`. Keep the server, data and settings fixed and leave the
probe disabled. All 15,600 replies matched. The p95 increase on A
recurred. On C the change was smaller during the repeat. Both queue
sizes admitted all 16 clients without retries.

| Graph | Clients | Refusals | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 2,410 → 0 | 29.0 → 63.6 | 84.9 → 98.5 | 484.8 → 112.3 |
| C | 16 | 0 → 0 | 61.3 → 61.9 | 192.0 → 193.7 | 225.8 → 239.0 |

| Graph | Clients | CPU | Peak RSS | Warm time | p50 | p95 | p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | −7.5% | +0.2% | −10.0% | +117.4% | +19.6% | −76.6% |
| C | 16 | −0.2% | 0.0% | +1.5% | −1.2% | +1.9% | +5.2% |

## Wait for the worker before sending the body

For 32 clients, repeat six alternating pairs on each network with
`--measure-admission` on both sides. Use the same binary and the
probe from `9fd7450`. All 14,040 responses matched the ordinary
uploads. In this separate experiment, measure up to receipt of
`100 Continue`. This includes scheduling, headers, previous attempts,
reconnection and backoff. The extra transport step holds an active
worker while the client starts uploading. Avoid subtracting these
percentiles from those in the ordinary run.

| Graph | Operation | Refusals | Wait p50 ms | Wait p95 ms | Wait p99 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| A | Matrix | 965 → 0 | 13.9 → 46.5 | 104.8 → 63.7 | 427.4 → 72.8 |
| A | Depart | 212 → 0 | 13.2 → 46.7 | 44.8 → 63.5 | 434.6 → 68.5 |
| A | Arrive | 192 → 0 | 12.7 → 41.9 | 29.3 → 61.4 | 445.5 → 69.2 |
| B | Matrix | 3,404 → 0 | 82.2 → 261.2 | 982.0 → 310.0 | 2326.5 → 328.2 |
| B | Depart | 592 → 0 | 80.8 → 257.6 | 229.2 → 299.9 | 2151.9 → 323.9 |
| B | Arrive | 783 → 0 | 77.8 → 251.4 | 278.0 → 288.6 | 2503.8 → 313.1 |
| C | Matrix | 2,013 → 0 | 36.8 → 130.9 | 414.7 → 181.0 | 1200.0 → 205.6 |
| C | Depart | 613 → 0 | 38.3 → 131.8 | 504.2 → 179.2 | 1167.7 → 196.7 |
| C | Arrive | 361 → 0 | 35.6 → 133.9 | 108.8 → 169.6 | 1218.0 → 197.0 |

Median waits increased for every operation. The worst delays from
repeated refusals fell sharply. On B with eight waiting places,
matrix admission alone reached 2.33 s at p99. With 24 it took
328 ms. The full response time in this probe includes uploading
the body, computing the answer and checking it.

| Graph | Clients | Refusals | Full p50 ms | Full p95 ms | Full p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 1,369 → 0 | 28.4 → 59.4 | 68.7 → 96.0 | 450.3 → 105.0 |
| B | 32 | 4,779 → 0 | 164.5 → 338.2 | 486.3 → 424.2 | 2441.3 → 456.5 |
| C | 32 | 2,987 → 0 | 74.7 → 161.2 | 461.6 → 277.3 | 1396.0 → 308.7 |

## Repeat with 64 clients

Keep the eight workers and one-second timeout. Increase the number
of clients to 64 and compare 24 with 56 waiting places. Use the same
driver as the repeat above, ordinary uploads and six alternating
pairs on each graph. All 14,040 replies matched.

| Graph | Clients | Refusals | CPU s | Peak MiB | Warm s |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 64 | 2,674 → 0 | 6.31 → 6.22 | 96.0 → 96.9 | 0.812 → 0.778 |
| B | 64 | 9,940 → 0 | 37.48 → 36.56 | 320.6 → 322.7 | 4.902 → 4.628 |
| C | 64 | 8,913 → 41 | 22.19 → 22.62 | 292.2 → 292.5 | 3.437 → 3.293 |

| Graph | Clients | Listen ms | First six ms | Warm requests/s |
| --- | ---: | ---: | ---: | ---: |
| A | 64 | 27.7 → 28.3 | 113.9 → 116.7 | 472.8 → 493.4 |
| B | 64 | 100.6 → 92.5 | 343.3 → 336.3 | 78.3 → 83.0 |
| C | 64 | 130.6 → 149.4 | 1055.6 → 1150.0 | 120.1 → 121.3 |

| Graph | Clients | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 64 | 61.8 → 124.0 | 416.2 → 159.0 | 523.0 → 173.9 |
| B | 64 | 386.5 → 766.1 | 2439.9 → 856.7 | 3152.1 → 891.6 |
| C | 64 | 264.6 → 529.5 | 1654.2 → 731.5 | 2348.0 → 806.9 |

A larger queue reduced total refusals from 21,527 to 41.
Two runs on C accounted for all 41, with 13 and 28 refusals.
Even with enough places, waiting can still time out. Both a full
queue and a timeout produce the same busy response.


### Check the waiting deadline

Repeat the C workload with 64 clients and 56 waiting places in
eight alternating pairs. Compare a one-second wait with ten
seconds per attempt. All 6,240 responses agreed. Neither side saw
a refusal this time. The 41 earlier refusals did not recur under
the original timeout. The repeat cannot establish that increasing
the timeout would have avoided them.

| Wait limit | CPU s | Peak MiB | Warm s | p50 ms | p95 ms | p99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 s | 21.97 | 292.4 | 2.982 | 462.1 | 672.1 | 740.2 |
| 10 s | 22.07 | 294.1 | 2.914 | 457.4 | 679.4 | 748.9 |

These are closed-loop tests. They do not establish sustainable
arrivals per second or a bound on application latency. For a service
with a fixed deadline, reserve time for upload, computation and
reading the last record. Limit the calls in flight at the source.
When overload lasts longer than the burst, increasing the waiting
limit alone can leave a caller too little time to use the result.
