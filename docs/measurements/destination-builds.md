# Sharing an in-progress destination search

A [cached destination](destination-bounds.md) can serve readers
that arrive after the initial search. A burst can arrive earlier.
Hold the first computation open and ask for the same key with a
short deadline. The [regression test](../../crates/kernel/src/options/bounds/destinations/tests.rs)
counted two searches before this change. Now the second reader
can cancel and the first search finishes once. Further readers
can still use the published answer.

[Forced overlaps](../../crates/kernel/src/options/bounds/destinations/pending/tests.rs)
check eight readers on a single key. The owner can leave without
publishing, for instance when an exact bound cannot fit in an entry.
Unrelated work proceeds even with eight pending keys.

## Method

On 29 December 2026 compare `4524d02` with `cf7bba1`. Use the same
[host, release build and three graphs](concurrent-routing.md#workload).
The HTTP executables occupy 9,567,344 and 9,567,008 bytes. No change
to the graph files. For every HTTP row run six fresh process pairs
with alternating binary order. Use one worker per client, one routing
thread per request and no admission queue or retry.

Report median process CPU seconds and peak MiB including startup,
graph loading and the serial reference. The other columns cover the
warm requests. Latencies exclude the synchronization barrier. Use
the median of within-pair changes for percentages.

## Simultaneous requests

Use the [same eight calls](destination-bounds.md#synchronized-requests)
and [barriers](../measurements.md#send-one-request-to-all-clients-together)
with `--clients 1 4 8 --passes 8 --repeats 6 --synchronize-clients`.
Each server answers eight serial and 64 warm requests. At eight
clients, the same request starts on every worker in each round.

### Keep the service fixed

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.157 → 0.157 | 74.5 → 74.5 | 0.089 → 0.088 | 1.09 → 1.09 | 3.03 → 3.04 |
| A | 4 | 0.243 → 0.234 | 83.0 → 82.8 | 0.045 → 0.045 | 1.70 → 1.71 | 8.09 → 7.97 |
| A | 8 | 0.312 → 0.300 | 93.1 → 93.3 | 0.036 → 0.036 | 2.74 → 2.50 | 9.78 → 9.59 |
| B | 1 | 0.454 → 0.455 | 254.6 → 254.6 | 0.322 → 0.321 | 6.45 → 6.46 | 10.54 → 10.52 |
| B | 4 | 0.866 → 0.725 | 264.9 → 264.4 | 0.190 → 0.172 | 11.90 → 11.15 | 18.50 → 16.31 |
| B | 8 | 1.034 → 0.870 | 279.5 → 278.4 | 0.133 → 0.126 | 15.14 → 13.48 | 20.82 → 19.95 |
| C | 1 | 0.721 → 0.720 | 273.5 → 273.5 | 0.097 → 0.096 | 1.05 → 1.05 | 4.43 → 4.43 |
| C | 4 | 0.782 → 0.754 | 275.4 → 274.6 | 0.037 → 0.037 | 1.58 → 1.54 | 5.17 → 5.04 |
| C | 8 | 0.819 → 0.769 | 280.4 → 279.1 | 0.030 → 0.029 | 2.80 → 2.67 | 6.79 → 6.80 |

With eight clients, paired CPU time fell by 4.6%, 16.6% and 6.2%
on A, B and C. Peak RSS changed by less than 0.5%. The p95 rose by
0.6% on A and 0.3% on C and fell by 4.3% on B. Four clients used
less CPU and had lower paired p95 on every graph.

### Alternate interpolation rules

Change from `equal_stops` to `distance` every second request. Each
policy change replaces the service index and its destination store.
The two synchronized workloads verified 15,552 identical responses.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.567 → 0.571 | 74.8 → 74.7 | 0.461 → 0.464 | 8.50 → 8.52 | 12.10 → 12.23 |
| A | 4 | 0.395 → 0.379 | 83.2 → 83.1 | 0.149 → 0.149 | 10.52 → 10.93 | 17.47 → 17.62 |
| A | 8 | 0.428 → 0.406 | 94.5 → 94.7 | 0.089 → 0.088 | 11.12 → 11.38 | 19.81 → 19.58 |
| B | 1 | 1.654 → 1.652 | 260.0 → 259.9 | 1.406 → 1.405 | 21.31 → 21.44 | 25.92 → 25.92 |
| B | 4 | 1.271 → 1.097 | 267.3 → 266.9 | 0.466 → 0.443 | 28.35 → 27.02 | 33.81 → 31.41 |
| B | 8 | 1.188 → 1.032 | 281.6 → 278.8 | 0.249 → 0.243 | 29.58 → 29.07 | 34.87 → 33.49 |
| C | 1 | 1.184 → 1.165 | 274.0 → 273.9 | 0.499 → 0.500 | 8.23 → 8.23 | 10.43 → 10.53 |
| C | 4 | 0.938 → 0.895 | 275.6 → 274.9 | 0.135 → 0.133 | 8.77 → 8.46 | 10.95 → 11.06 |
| C | 8 | 0.920 → 0.857 | 281.2 → 279.1 | 0.075 → 0.073 | 9.10 → 8.77 | 12.33 → 12.13 |

With eight clients, paired CPU time fell by 4.5–13.4%. Peak RSS rose
by 0.4% on A and fell by 0.9% and 0.7% on B and C. Paired p95 rose by
1.0% on A and fell by 5.2% on B and 1.9% on C. At one client, the
largest CPU increase was 2.0% on B. Sharing requires overlap.

## Independent requests

Repeat [the fixed-service workload](destination-bounds.md#fixed-service)
with 24 independent calls, rotating the first request between clients.
Use `--clients 1 4 8 --passes 24 --repeats 6`. All 64,800 responses
matched.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1.047 → 1.026 | 76.7 → 76.7 | 0.929 → 0.908 | 1.00 → 0.96 | 5.56 → 5.54 |
| A | 4 | 2.009 → 1.983 | 93.1 → 93.8 | 0.469 → 0.469 | 1.79 → 1.76 | 9.03 → 9.30 |
| A | 8 | 2.667 → 2.658 | 110.7 → 110.9 | 0.349 → 0.354 | 2.71 → 2.78 | 15.32 → 15.31 |
| B | 1 | 3.931 → 3.704 | 256.8 → 256.6 | 3.838 → 3.506 | 6.33 → 5.95 | 14.31 → 13.00 |
| B | 4 | 5.921 → 5.658 | 270.0 → 269.6 | 1.485 → 1.457 | 10.31 → 10.30 | 21.71 → 21.32 |
| B | 8 | 6.792 → 6.761 | 277.6 → 277.6 | 0.953 → 0.942 | 12.32 → 12.33 | 27.13 → 26.34 |
| C | 1 | 1.498 → 1.496 | 274.1 → 273.9 | 0.820 → 0.820 | 1.09 → 1.10 | 4.42 → 4.42 |
| C | 4 | 2.043 → 2.035 | 280.2 → 280.2 | 0.335 → 0.334 | 1.62 → 1.61 | 6.49 → 6.44 |
| C | 8 | 2.357 → 2.305 | 292.4 → 291.0 | 0.235 → 0.233 | 2.40 → 2.36 | 7.96 → 7.79 |

With eight independent clients, paired CPU time stayed within 0.1%
of the baseline on A and B and fell by 1.6% on C. Paired p95 rose by
0.3% on A and fell by 1.4% on B and 1.6% on C. On A it rose by 3.4%
at four clients. Changes with a single client include run-to-run
variation. A single client never waits for a concurrent search.

### Repeat the four-client case on A

Keep four independent clients and increase to 96 passes and eight
process pairs. All 37,248 additional replies matched.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 4 | 6.562 → 6.447 | 93.2 → 92.9 | 1.701 → 1.677 | 1.87 → 1.84 | 8.96 → 9.00 |

The paired p95 remained higher, by 1.7%. Median p95 across processes
rose by 0.04 ms. Paired CPU time fell by 1.0% and peak RSS by 0.9%.
The small resource savings here do not establish equal tail latency.

## Native journeys

Repeat the [serial journey check](../measurements.md#compare-native-journeys)
with 96 pairs, three passes and four process pairs per graph. All
6,912 responses matched. The first reply includes startup and graph
loading. The p50 and p95 cover replays.

| Graph | CPU s | Wall s | Peak MiB | First reply ms | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.391 → 0.393 | 0.410 → 0.412 | 75.3 → 75.2 | 32.9 → 33.8 | 0.729 → 0.711 | 1.602 → 1.547 |
| B | 1.793 → 1.794 | 1.854 → 1.855 | 256.4 → 256.4 | 109.2 → 111.7 | 6.377 → 6.364 | 8.380 → 8.552 |
| C | 0.429 → 0.424 | 0.452 → 0.447 | 270.7 → 270.5 | 115.9 → 115.5 | 0.674 → 0.663 | 1.749 → 1.669 |

The serial stream's first response took longer on A and B. Median
replay p95 rose by 0.172 ms on B and fell on A and C. Total median
CPU time changed by at most 5 ms in either direction.
