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

## Vary the requests to the packaged command

On 30 December 2026 run the [ZIP executable](http-rate.md#check-the-packaged-command)
at `3876443` on the same host and graph files. Use the same
[512 varied requests per graph](#vary-the-points-and-request-sizes)
and [schedule](#offer-256-calls-per-second). Check the workload and
reference hashes against the earlier trial. Keep the 100 ms queue
limit and the 250 ms budget from scheduled arrival through verification.
Include late responses in p95. Count every scheduled call.

First run one process per graph. All 44,781 completed responses
matched. Of the 49,152 arrivals, 44,769 met the deadline. The 12
late responses were matrices on B. The service refused 4,371 calls.
The 3,072 serial checks passed.

| Graph | Build | On time | Late | Refused | No client | Expired | p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | ZIP | 16,359 | 0 | 25 | 0 | 0 | 12.89 |
| B | ZIP | 12,026 | 12 | 4,346 | 0 | 0 | 166.52 |
| C | ZIP | 16,384 | 0 | 0 | 0 | 0 | 18.94 |

| Graph | Build | Listen ms | Initial s | CPU s | Peak MiB | Wall s | Final s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | ZIP | 42.10 | 4.24 | 105.45 | 80.12 | 64.01 | 2.96 |
| B | ZIP | 92.04 | 13.11 | 527.48 | 278.72 | 64.13 | 12.24 |
| C | ZIP | 127.69 | 5.50 | 134.47 | 275.72 | 64.01 | 3.33 |

Then alternate the earlier command (`0ebc8a1`, 9,720,544 bytes)
and the ZIP executable (8,852,896 bytes) under the same driver.
Run the earlier build first on each graph and reverse the order
in the second round. Each row covers 32,768 arrivals across two
processes. Add the counts. Report the median of the two runs for
the other columns. CPU and peak RSS include loading and the two
serial passes. The scheduled wall time includes draining replies.

| Graph | Build | On time | Late | Refused | No client | Expired | p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Earlier | 32,768 | 0 | 0 | 0 | 0 | 14.57 |
| A | ZIP | 32,746 | 0 | 22 | 0 | 0 | 21.08 |
| B | Earlier | 16,726 | 655 | 15,384 | 3 | 0 | 241.56 |
| B | ZIP | 21,243 | 121 | 11,404 | 0 | 0 | 191.10 |
| C | Earlier | 32,764 | 0 | 4 | 0 | 0 | 22.39 |
| C | ZIP | 32,759 | 0 | 9 | 0 | 0 | 19.55 |

| Graph | Build | Listen ms | Initial s | CPU s | Peak MiB | Wall s | Final s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Earlier | 53.99 | 5.56 | 116.36 | 83.03 | 64.01 | 3.14 |
| A | ZIP | 30.04 | 4.80 | 152.31 | 82.95 | 64.01 | 3.36 |
| B | Earlier | 129.66 | 13.24 | 492.40 | 314.09 | 64.19 | 15.03 |
| B | ZIP | 102.13 | 12.53 | 526.48 | 310.88 | 64.16 | 12.75 |
| C | Earlier | 133.65 | 5.71 | 160.73 | 274.22 | 64.02 | 4.62 |
| C | ZIP | 141.70 | 5.53 | 138.46 | 274.15 | 64.02 | 3.46 |

Of 196,608 arrivals, 169,782 matched, including 776 late
responses. The server refused 26,823 requests. Three could not
start for lack of a client. None expired before dispatch. All
12,288 serial checks passed.

On B, the ZIP delivered 318 more timely replies in the first
pair and 4,199 more in the second. On A it missed 22 in the first
pair and tied in the second. On C the change was zero and −5.
The ZIP's median server CPU time was 36 seconds higher on A and
34 seconds higher on B. The trials completed different amounts of
work. Other builds and tests ran on the host, including during
the second A trial with the ZIP.

For B, read each pair of numbers as earlier build / ZIP. Durations
are `journey_durations`, grouped by clock direction. The final column
is the longest sequence of missed deadlines in scheduled order
**within that operation** in either run. A late, refused or unsent
call counts as one miss.

| Operation on B | Arrivals | On time | Late | Refused | No client | p95 ms | Consecutive misses |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Durations, arrival | 4,096 | 2,148 / 2,703 | 0 / 0 | 1,947 / 1,393 | 1 / 0 | 130.8 / 103.0 | 14 / 8 |
| Durations, departure | 4,096 | 2,173 / 2,711 | 4 / 2 | 1,919 / 1,383 | 0 / 0 | 152.1 / 116.6 | 12 / 9 |
| Matrix | 16,384 | 8,040 / 10,533 | 651 / 119 | 7,691 / 5,732 | 2 / 0 | 264.2 / 207.6 | 33 / 48 |
| Route, arrival | 4,096 | 2,200 / 2,634 | 0 / 0 | 1,896 / 1,462 | 0 / 0 | 108.7 / 86.0 | 19 / 9 |
| Route, departure | 4,096 | 2,165 / 2,662 | 0 / 0 | 1,931 / 1,434 | 0 / 0 | 106.5 / 84.6 | 13 / 9 |

The ZIP delivered more timely answers for each operation on B. Even
so, 48 successive matrix requests missed their deadline in one trial,
up from a maximum of 33 with the earlier build. A lower p95 among
completed requests can hide longer periods without a timely matrix.

### Check the clocks and the host load

Repeat the two alternating pairs without competing project builds.
Sample the host about every five seconds. None of the 181 samples
found Cargo, rustc, rustdoc, Clippy or Maturin. There were 172,719
matching replies including 498 late, 23,834 refusals and 55 calls
without a client. No call expired before sending. All 12,288 serial
checks matched.

On B, timely replies rose from 19,808 to 21,725. The longest matrix
misses went from 68 in the earlier build to 23 in the ZIP, reversing
the first comparison. File timestamps revealed gaps of up to
504 seconds beyond the elapsed times and planned pauses. The
monotonic timer can exclude host sleep. Retain the answer checks
and report these trials separately from the timing comparison.

### Repeat while recording both clocks

Use the same order, calls and limits. Compare the elapsed wall
clock with the monotonic timer at server startup, during the run
and at exit. When either process differs by more than the 250 ms
caller budget, set aside the **whole pair** for timing and repeat
in the same order. Keep the results for correctness.

In the second round B and C both had interruptions. One further
pair on C had to be repeated. The three excluded pairs cover
98,304 calls. There were 86,517 verified replies, including 530
late ones, 11,576 refusals, 151 calls without a client and 60 that
expired before dispatch. All 6,144 serial checks passed.

In the retained 12 processes the largest observed clock difference
was below 5 ms. None of the 180 samples found a build in progress.
The server used at most nine sampled threads. All 196,608 calls
were sent. Of these, 175,700 matched, including 126 late replies.
There were 20,908 refusals. All 12,288 serial checks passed.

| Graph | Build | On time | Late | Refused | No client | Expired | p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Earlier | 32,768 | 0 | 0 | 0 | 0 | 15.74 |
| A | ZIP | 32,768 | 0 | 0 | 0 | 0 | 15.07 |
| B | Earlier | 22,563 | 24 | 10,181 | 0 | 0 | 179.32 |
| B | ZIP | 21,945 | 102 | 10,721 | 0 | 0 | 187.95 |
| C | Earlier | 32,765 | 0 | 3 | 0 | 0 | 19.62 |
| C | ZIP | 32,765 | 0 | 3 | 0 | 0 | 20.68 |

| Graph | Build | Listen ms | Initial s | CPU s | Peak MiB | Wall s | Final s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | Earlier | 41.62 | 4.83 | 124.63 | 86.00 | 64.01 | 3.33 |
| A | ZIP | 32.13 | 4.42 | 119.79 | 82.30 | 64.01 | 3.69 |
| B | Earlier | 119.32 | 13.28 | 523.09 | 272.20 | 64.12 | 13.06 |
| B | ZIP | 108.80 | 12.89 | 524.15 | 278.75 | 64.16 | 12.57 |
| C | Earlier | 124.05 | 5.81 | 144.19 | 274.32 | 64.02 | 3.79 |
| C | ZIP | 145.51 | 5.94 | 146.29 | 274.11 | 64.02 | 3.55 |

On B the ZIP returned 1,847 fewer timely answers when it ran
second and 1,229 more when it ran first. Across the two runs it
delivered 618 fewer on time. Its peak RSS was higher by 6.55 MiB
and its server CPU time was higher by 1.06 s, comparing medians.
There were 102 late matrices in the ZIP runs. In the earlier runs
22 matrices and two departure duration requests were late.
The longest sequence of missed matrices was 11 for the ZIP and 34
for the earlier build. A and C tied in timely answers overall.

The measurements compare complete commands with different features
and source revisions. Background activity varied. The change in
timely answers on B reversed with run order and across trials.
Use your own mix and deadline to choose the
[queue and caller limits](../http.md#absorb-a-short-burst).
