# Sharing repeated destination bounds

A [destination lookup](../../ARCHITECTURE.md#where-resources-go)
can now pin an immutable entry and read one state at a time. Previously
a hit expanded every stop into two private arrays. Holding a reference
avoids that allocation. A miss still computes both sets of bounds.

| Graph | Stops | Old payload B | Time and boarding payload B | Private arrays avoided per hit B |
| --- | ---: | ---: | ---: | ---: |
| A | 2,900 | 34,800 | 17,400 | 69,600 |
| B | 23,213 | 278,556 | 139,278 | 557,112 |
| C | 10,320 | 123,840 | 61,920 | 247,680 |

The sizes above count only the stop rows. Each stored entry also
charges every leg from a platform to the destination. On B even the
old rows alone exceeded 256 KiB. A smaller encoding allows reuse when
the legs and rows fit together. An extra entry can raise resident
memory. With either encoding the store retains up to 2 MiB of payload
and 64 destinations per service index. Readers can outlive eviction.

[Tests](../../crates/kernel/src/options/bounds/destinations/tests.rs)
compare every field across 22,000 stops. They check a finite count
of 254, the wider representation at 255, unreachable states, the last
entry that fits and eight readers holding an evicted destination.
Keep the full representation when walking is an objective or either
walking bound is nonzero. When the full representation also fails,
compute the exact bounds again on the next request.

## Fixed service

On 29 December 2026 compare `10ad920` and `4524d02` on the
[concurrency panel host and three saved graphs](concurrent-routing.md#workload).
The release binaries with HTTP and without file exports occupy
9,547,856 and 9,567,344 bytes. The graph format and files are unchanged.

Use [the comparison driver](../../scripts/compare_http.py) with
`--clients 1 4 8 --passes 24 --repeats 6`. Run one fresh server at
a time and alternate the order of the binaries. Rotate the first
request across clients. Use one worker per client, one routing thread
per request and the [24 fixed-speed calls](../measurements.md#concurrent-requests-across-networks).
Each process makes 24 serial and 576 warm calls. All 64,800 responses
matched, including geometry and estimates.

The tables report medians across processes. CPU time and peak RSS
include startup, loading and the serial reference. Elapsed time and
latency cover only warm requests. Percentages use the median of
within-pair changes.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1.029 → 1.024 | 76.8 → 76.7 | 0.912 → 0.909 | 0.96 → 0.96 | 5.52 → 5.52 |
| A | 4 | 2.006 → 2.004 | 92.3 → 93.0 | 0.469 → 0.467 | 1.77 → 1.75 | 9.01 → 9.00 |
| A | 8 | 2.680 → 2.702 | 110.2 → 111.6 | 0.350 → 0.356 | 2.74 → 2.80 | 15.38 → 15.35 |
| B | 1 | 4.500 → 3.208 | 255.9 → 256.3 | 4.352 → 3.060 | 7.19 → 4.83 | 13.40 → 10.50 |
| B | 4 | 8.183 → 5.840 | 266.4 → 269.0 | 2.056 → 1.462 | 13.43 → 10.27 | 24.56 → 21.65 |
| B | 8 | 9.652 → 6.817 | 274.2 → 277.9 | 1.273 → 0.955 | 16.26 → 12.16 | 32.02 → 27.10 |
| C | 1 | 1.495 → 1.494 | 274.1 → 274.2 | 0.808 → 0.814 | 1.08 → 1.09 | 4.38 → 4.40 |
| C | 4 | 2.032 → 2.061 | 280.7 → 280.2 | 0.333 → 0.333 | 1.61 → 1.61 | 6.44 → 6.44 |
| C | 8 | 2.323 → 2.321 | 290.9 → 290.6 | 0.232 → 0.234 | 2.42 → 2.38 | 7.72 → 8.07 |

On B paired CPU time fell by 26.6–29.4% and p95 by 12.4–17.0%.
The largest increase in median peak RSS was 3.7 MiB with eight
clients. On A and C paired CPU time stayed within 1.2% of the
baseline. At eight clients paired p95 rose by 0.3% on A and 4.6%
on C.

## Synchronized requests

Use the first eight fixed requests, `--clients 1 4 8 --passes 8`,
`--repeats 4` and [synchronized clients](../measurements.md#send-one-request-to-all-clients-together).
At eight clients each request has just one warm round in which all
eight clients ask for it together. Keep the service fixed for one
workload. For the other, [alternate interpolation](service-index.md#alternate-interpolation-rules)
to force service replacement. All 10,368 responses matched.

### Keep the service fixed

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.157 → 0.158 | 74.6 → 74.4 | 0.088 → 0.089 | 1.09 → 1.10 | 3.00 → 3.01 |
| A | 4 | 0.231 → 0.230 | 82.7 → 82.8 | 0.043 → 0.043 | 1.62 → 1.61 | 7.37 → 7.48 |
| A | 8 | 0.326 → 0.324 | 94.6 → 93.4 | 0.038 → 0.037 | 2.71 → 2.77 | 10.40 → 10.07 |
| B | 1 | 0.683 → 0.536 | 254.7 → 254.6 | 0.522 → 0.385 | 7.81 → 7.71 | 12.80 → 12.59 |
| B | 4 | 0.962 → 0.867 | 264.6 → 265.0 | 0.212 → 0.190 | 12.17 → 12.00 | 18.03 → 18.48 |
| B | 8 | 1.034 → 1.040 | 279.2 → 280.0 | 0.133 → 0.134 | 15.03 → 15.07 | 20.91 → 21.03 |
| C | 1 | 0.718 → 0.708 | 273.4 → 273.5 | 0.096 → 0.096 | 1.04 → 1.03 | 4.41 → 4.42 |
| C | 4 | 0.776 → 0.770 | 275.5 → 275.4 | 0.037 → 0.037 | 1.60 → 1.55 | 5.10 → 5.13 |
| C | 8 | 0.917 → 0.886 | 281.0 → 280.6 | 0.035 → 0.034 | 3.23 → 3.16 | 7.93 → 7.24 |

### Alternate interpolation

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.476 → 0.477 | 74.7 → 74.7 | 0.386 → 0.387 | 7.10 → 7.16 | 10.21 → 10.21 |
| A | 4 | 0.366 → 0.370 | 83.2 → 83.4 | 0.139 → 0.140 | 9.78 → 9.76 | 16.57 → 16.34 |
| A | 8 | 0.456 → 0.459 | 95.4 → 94.5 | 0.094 → 0.094 | 12.24 → 12.33 | 20.61 → 21.06 |
| B | 1 | 1.754 → 1.801 | 257.5 → 260.0 | 1.511 → 1.515 | 23.12 → 23.17 | 28.50 → 27.93 |
| B | 4 | 1.411 → 1.399 | 266.6 → 268.1 | 0.507 → 0.521 | 30.57 → 31.41 | 35.56 → 37.12 |
| B | 8 | 1.329 → 1.420 | 280.0 → 279.0 | 0.282 → 0.306 | 34.08 → 36.61 | 41.07 → 42.53 |
| C | 1 | 1.352 → 1.458 | 274.1 → 274.1 | 0.583 → 0.613 | 9.56 → 9.89 | 12.27 → 13.34 |
| C | 4 | 0.940 → 0.958 | 276.0 → 275.8 | 0.134 → 0.134 | 8.74 → 8.63 | 10.88 → 11.00 |
| C | 8 | 0.915 → 0.917 | 281.6 → 281.0 | 0.075 → 0.075 | 9.17 → 9.11 | 12.35 → 12.26 |

On B the benefit of many independent replays disappears at eight
synchronized clients. Paired CPU time rose by 0.5% with a fixed
service and by 4.5% when the service index changed. Sharing an
existing entry still permits simultaneous misses to compute the
same destination independently.

## Repeat the higher latency cases

Use eight clients and eight process pairs. On C increase independent
passes from 24 to 96. On B keep the same eight synchronized passes
per process to preserve the number of simultaneous misses. All 39,552
additional responses matched.

| Graph and workload | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| C independent | 8 | 6.968 → 6.924 | 291.9 → 290.6 | 1.006 → 0.986 | 2.83 → 2.76 | 9.10 → 8.94 |
| B fixed | 8 | 1.205 → 1.157 | 278.1 → 277.9 | 0.152 → 0.149 | 16.90 → 16.94 | 24.71 → 23.07 |
| B alternating | 8 | 1.271 → 1.188 | 280.0 → 278.2 | 0.270 → 0.254 | 33.13 → 30.32 | 37.37 → 35.63 |

The earlier p95 increases did not recur. Paired p95 fell by 1.8%
on C and by 3.5% and 0.4% on B with fixed and alternating policies.
Paired CPU time changed by less than 1.3% on all three. The variation
across runs warrants checking latency on the intended workload.

## Native journeys

Run [the journey comparison](../measurements.md#compare-native-journeys)
with 96 pairs per graph, three passes and four process pairs.
All 6,912 replies matched. The first reply includes startup and
graph loading. The last two columns measure replays.

| Graph | CPU s | Wall s | Peak MiB | First reply ms | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.391 → 0.398 | 0.410 → 0.418 | 75.2 → 75.4 | 33.2 → 33.9 | 0.726 → 0.730 | 1.540 → 1.563 |
| B | 1.953 → 1.834 | 2.016 → 1.898 | 255.1 → 256.4 | 111.6 → 110.1 | 6.429 → 6.439 | 8.434 → 8.624 |
| C | 0.495 → 0.427 | 0.520 → 0.451 | 270.6 → 270.6 | 118.2 → 116.9 | 0.730 → 0.667 | 2.238 → 1.696 |

The serial stream used less CPU on B and C. Time to first reply
and CPU time rose on A. The replay p95 rose on A and B. Use actual
destination repetition and concurrency when sizing a deployment.
