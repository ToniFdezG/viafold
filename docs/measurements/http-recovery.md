# Recover after HTTP overload

Test [strict deadlines](../http.md#absorb-a-short-burst) with the
[same host, graphs and request limits](concurrent-routing.md#workload).
Use Rust 1.97.1, Python 3.13 and the HTTP release profile without
file exports on 29 December 2026. Compare `2e74c9b` (9,696,768 bytes)
with `0ebc8a1` (9,720,544 bytes). Run one server process at a time.
The tests for a delayed [worker](../../tests/support/http_admission.rs),
[upload](../../tests/support/http.rs) and [socket](../../src/bin/viafold/http/transport/tests.rs)
control the order of wake-ups. Load tests alone cannot prove that
a deadline holds.

## Compare the timeout change

Use the original six eight-by-eight requests. Run
[the paired comparison](../../scripts/compare_http.py) with
`--clients 1 8 32 --workers 8 --routing-threads 8 --queue-timeout-ms 100 --max-queued 8 --retry-busy 100 --by-operation --repeats 4 --passes 32`.
Alternate process order. All 13,824 warm and 432 serial answers
matched. Refusals count attempts before retry. Latencies include
retries. Each column gives the median of four processes before → after.

| Graph | Clients | Warm p50 ms | p95 ms | p99 ms | Calls/s | Refusals, sum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 6.7 → 6.8 | 31.4 → 31.5 | 45.2 → 32.8 | 71.2 → 73.1 | 0 → 0 |
| A | 8 | 11.1 → 11.2 | 54.6 → 53.1 | 56.1 → 61.1 | 356.2 → 367.6 | 0 → 0 |
| A | 32 | 28.3 → 28.8 | 235.5 → 213.0 | 306.1 → 278.9 | 420.2 → 436.6 | 659 → 628 |
| B | 1 | 40.4 → 39.6 | 86.4 → 84.5 | 95.6 → 92.2 | 20.1 → 20.6 | 0 → 0 |
| B | 8 | 128.3 → 127.4 | 277.7 → 274.9 | 305.5 → 297.9 | 52.8 → 54.4 | 0 → 0 |
| B | 32 | 264.4 → 264.4 | 1,503.5 → 1,484.7 | 2,326.0 → 2,419.3 | 52.1 → 53.5 | 3,548 → 3,298 |
| C | 1 | 8.1 → 8.1 | 92.7 → 93.5 | 96.1 → 96.6 | 33.3 → 33.0 | 0 → 0 |
| C | 8 | 19.5 → 19.1 | 197.8 → 202.0 | 250.4 → 240.2 | 123.5 → 124.5 | 0 → 0 |
| C | 32 | 97.1 → 94.5 | 762.5 → 694.5 | 1,079.7 → 959.2 | 109.4 → 114.5 | 1,377 → 1,236 |

CPU and peak RSS cover the server lifetime. Startup ends at the
listening socket. The first six serial requests precede the warm
wall time. Neither time includes compilation.

| Graph | Clients | CPU s | Peak MiB | Startup ms | First six ms | Warm wall s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 2.8 → 2.7 | 74.6 → 73.4 | 24.3 → 24.1 | 104.5 → 103.2 | 2.70 → 2.63 |
| A | 8 | 4.1 → 4.0 | 95.7 → 95.2 | 30.1 → 29.4 | 120.2 → 115.9 | 0.54 → 0.52 |
| A | 32 | 3.5 → 3.4 | 94.5 → 95.0 | 30.9 → 30.8 | 121.2 → 120.3 | 0.46 → 0.44 |
| B | 1 | 9.9 → 9.7 | 262.1 → 261.9 | 78.4 → 76.6 | 321.5 → 314.5 | 9.58 → 9.31 |
| B | 8 | 27.1 → 26.7 | 320.6 → 318.2 | 134.6 → 135.1 | 417.0 → 440.6 | 3.64 → 3.53 |
| B | 32 | 26.7 → 26.6 | 319.8 → 321.4 | 136.2 → 128.3 | 448.6 → 445.3 | 3.68 → 3.59 |
| C | 1 | 6.7 → 6.8 | 272.5 → 272.4 | 106.0 → 106.1 | 889.5 → 885.8 | 5.77 → 5.81 |
| C | 8 | 12.2 → 12.3 | 294.6 → 292.6 | 167.4 → 168.5 | 969.7 → 990.4 | 1.56 → 1.54 |
| C | 32 | 13.5 → 13.2 | 289.4 → 289.9 | 178.6 → 175.8 | 1,059.0 → 1,012.2 | 1.75 → 1.68 |

With 32 clients all three mixed p95 values fell. B still took
2.42 seconds at p99. Its matrix p95 rose 8.9% and the arrival
p95 on C rose 53.0% by the median of paired changes. Each arrival
series contains only 32 samples per process. Changes of paired
percentages can differ from ratios of column medians. Keep the
deadline correction for correctness. These observations do not
establish a throughput improvement.

## Vary the points and request sizes

On each graph start with the 48 origins and 48 destinations from
the six requests. Use 64 shuffles of the following eight calls.

| Operation | Direction | Origins × destinations |
| --- | --- | --- |
| `matrix` | Departure | 1 × 32, 4 × 8, 16 × 4, 8 × 16 |
| `journey_durations` | Departure, arrival | 2 × 3, 3 × 2 |
| `route` | Arrival, departure | 1 × 1 each |

Reset Python's `random.Random(82605)` for each graph. Shuffle in
this initial order for each set of eight calls. Start with the small
matrix, departure durations, second matrix, arrival route, third
matrix, arrival durations, departure route and largest matrix.
Choose one of the original four matrix clocks at random for each
matrix. Keep the other two clocks by direction. Shift each call
by an integer drawn uniformly from −299 through 299 seconds. Draw
origins then destinations with replacement. Add independent uniform
offsets of up to 0.0002 degrees per axis, round to seven decimals
and redraw offsets for repeated points. This gives 512 different
calls and 6,592 distinct points per graph.

The ordered one-thread streams from both builds matched across
51,840 cells and routes. A, B and C respectively included 1,640,
152 and 591 unreachable matrix cells and 9, 0 and 5 missing
journeys. Compare complete HTTP answers with the serial fingerprints.
Use eight requested threads per call and eight workers within eight
routing threads for the following checks on `0ebc8a1`.

## Offer 256 calls per second

Use [the fixed schedule](../measurements.md#schedule-arrivals-at-a-fixed-rate)
with 32 clients, 32 passes, eight waiting places, a 100 ms queue
limit and a 250 ms budget measured from the scheduled arrival.
Do not retry. Each process receives 16,384 calls over 64 seconds
between two complete serial passes. All 49,152 arrivals were sent.
All 40,608 completed responses and 3,072 serial answers matched.

| Graph | Within 250 ms | Late | Refused | Total p50 ms | p95 ms | p99 ms | Dispatch p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 16,363 | 0 | 21 | 9.39 | 22.02 | 37.23 | 0.92 |
| B | 7,294 | 582 | 8,508 | 108.83 | 260.64 | 287.51 | 1.39 |
| C | 16,369 | 0 | 15 | 10.83 | 29.96 | 43.46 | 0.94 |

| Graph | Startup ms | Initial pass s | Scheduled wall s | Final pass s | CPU s | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 24 | 4.51 | 64.01 | 3.34 | 168.12 | 95.23 |
| B | 79 | 14.44 | 64.20 | 13.64 | 530.95 | 282.25 |
| C | 105 | 6.19 | 64.03 | 3.87 | 213.73 | 277.45 |

All late responses came from matrices on B. Of its 8,192 scheduled
matrices, 4,243 were refused, 3,367 met the deadline and 582 were
late. The p95 of completed matrices was 274 ms. The two directions
of `route` were below 114 ms at p95 among completed requests, yet
2,113 of 4,096 attempts were refused. A short wait can still allow
large matrices to occupy every worker. Test a separate admission
limit for costly calls before relying on mixed latency percentiles.
Do not select limits from graph identity. The counts measure one
run per graph on a shared development machine.

## Disconnect during a stream

Use 32 clients, 32 waiting places, a two-second queue timeout,
80 connection slots and a 45-second query timeout. Reshuffle
the 512 requests four times from seed 82605. Deal each permutation
round-robin. After each set of 16 complete requests, each caller
starts a 128 × 32 matrix, verifies HTTP 200 and disconnects. Half
also read and check the shape of the first row. The total is
6,144 verified replies and 384 interrupted reads. This counts
clients leaving. It cannot say how much work the server avoided.

Check health and readiness together, then wait 50 ms between pairs.
All 1,354 probes succeeded. Measure response time from sending a
complete request through reading its last record. Wall time includes
the disconnects and observing completion at half-second intervals.
Sample threads and RSS with `ps` and TCP descriptors with `lsof`.
The sampled maxima were nine threads and 34 TCP descriptors per process.
After 12 seconds idle all three returned to one thread and the listener.
Then check one call of each shape again. All 24 matched.

| Graph | Wall s | CPU s | p50 ms | p95 ms | p99 ms | Probes | Probe p99 / max ms | Final eight ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 5.13 | 38.27 | 52.8 | 136.8 | 196.5 | 190 | 2.1 / 2.2 | 54 |
| B | 25.49 | 194.03 | 242.8 | 637.3 | 1,322.9 | 936 | 3.5 / 65.9 | 195 |
| C | 6.14 | 43.49 | 64.2 | 155.6 | 664.1 | 228 | 1.7 / 3.1 | 72 |

| Graph | Startup ms | Initial RSS MiB | Peak MiB | After load MiB | Idle MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 26 | 68.75 | 105.27 | 97.89 | 97.67 |
| B | 77 | 243.47 | 329.50 | 285.38 | 285.16 |
| C | 98 | 266.25 | 300.19 | 254.36 | 254.14 |

On B, idle RSS stayed 41.69 MiB above the initial reading. C
finished below it. A drop in thread count does not imply a return
to startup memory. These single observations cannot separate live
cache entries from allocator retention or establish a long-term
memory bound. Use an extended soak before sizing the service.
