# Sharing service index preparation

A request can [join work for the same timetable](../../ARCHITECTURE.md#where-resources-go)
without waiting for a different walking policy. The [directory tests](../../crates/kernel/src/options/search/index/cache/tests.rs)
hold the first build open to check cancellation, retirement and takeover.
[Search tests](../../crates/kernel/src/options/search/index_tests.rs)
check the shared vehicle lists, continuation links and walking bounds
on an actual query. This page separates simultaneous demand from
independent arrivals.

## Inputs and checks

On 29 December 2026 compare `9fd588a` with `10ad920` on the
[concurrency panel host and three saved graphs](concurrent-routing.md#workload).
Use Rust 1.97.1 and Python 3.13 on macOS ARM64, ten logical CPUs and
24 GiB. Compile the release CLI with HTTP and without file exports.
The executables occupy 9,541,280 and 9,547,856 bytes. Run one fresh
server process at a time. Use four pairs with alternating binary order
for each graph, workload and client count. Each server runs one worker
per client and the default routing thread budget.

Use [the comparison driver](../../scripts/compare_http.py) with
`--clients 1 4 8 --passes 8 --repeats 4 --synchronize-clients` for the
first four workloads. Each process runs one serial pass and eight
[warm passes](../measurements.md#send-one-request-to-all-clients-together).
Every warm client starts the same request at each barrier. Complete
the entire round before starting the next one. Use the first eight
requests from the [fixed-speed workload](../measurements.md#concurrent-requests-across-networks).
Keep the same endpoints, service clocks, cost rules and one routing
thread per request. Change only the stated policy for even-numbered
calls, starting at call 2. Compare the entire response for every call
against the serial run and the baseline. All 20,736 responses matched.

Tables show the medians of four processes on each side. CPU time and
peak RSS include startup, graph loading and the serial reference.
Elapsed time covers warm rounds, including synchronization. Latency
excludes the barrier. Percentages use the median of the four paired
ratios, which can differ from the ratio of the two medians.

## Alternate interpolation rules

Switch from `equal_stops` to `distance` every second request. Every
change needs a new service index. With eight clients, paired CPU time
fell by 51.7%, 56.4% and 34.1% on A, B and C. Peak RSS fell by 5.1%,
10.5% and 4.9%. The p95 fell by 16.4%, 31.2% and 26.2%.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.487 → 0.476 | 74.6 → 74.8 | 0.397 → 0.385 | 7.22 → 7.11 | 10.42 → 10.17 |
| A | 4 | 0.810 → 0.425 | 86.5 → 83.1 | 0.177 → 0.159 | 12.05 → 11.22 | 20.88 → 19.03 |
| A | 8 | 0.998 → 0.482 | 99.5 → 94.5 | 0.117 → 0.097 | 15.30 → 12.82 | 25.80 → 21.93 |
| B | 1 | 1.681 → 1.635 | 257.3 → 257.6 | 1.431 → 1.384 | 21.70 → 20.98 | 26.38 → 25.77 |
| B | 4 | 2.435 → 1.306 | 281.9 → 267.1 | 0.569 → 0.461 | 33.56 → 28.05 | 42.65 → 31.85 |
| B | 8 | 2.957 → 1.290 | 313.4 → 280.2 | 0.367 → 0.265 | 44.11 → 31.64 | 53.35 → 36.54 |
| C | 1 | 1.184 → 1.141 | 274.0 → 273.9 | 0.499 → 0.485 | 8.23 → 7.98 | 10.45 → 10.17 |
| C | 4 | 1.320 → 1.007 | 282.2 → 276.0 | 0.160 → 0.137 | 9.82 → 8.77 | 12.90 → 11.12 |
| C | 8 | 1.498 → 0.980 | 296.2 → 281.6 | 0.115 → 0.076 | 12.39 → 9.12 | 17.12 → 12.53 |

## Alternate service dates

Use the following service date every second request. The active
service mask can stay the same across dates. With eight clients CPU
time fell by 55.9% on B and changed by less than 1% on A and C.
On B paired p95 fell by 30.9% and peak RSS by 11.2%.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.155 → 0.156 | 74.3 → 74.5 | 0.087 → 0.088 | 1.07 → 1.09 | 2.96 → 2.96 |
| A | 4 | 0.229 → 0.229 | 82.8 → 82.9 | 0.042 → 0.042 | 1.61 → 1.59 | 7.39 → 7.46 |
| A | 8 | 0.324 → 0.323 | 95.2 → 93.2 | 0.037 → 0.037 | 2.71 → 2.66 | 9.95 → 9.67 |
| B | 1 | 1.683 → 1.650 | 257.4 → 257.5 | 1.431 → 1.402 | 21.80 → 21.29 | 27.08 → 26.45 |
| B | 4 | 2.459 → 1.288 | 281.4 → 266.8 | 0.576 → 0.456 | 34.04 → 27.67 | 43.74 → 32.36 |
| B | 8 | 2.953 → 1.325 | 315.8 → 280.3 | 0.373 → 0.277 | 44.03 → 32.96 | 55.29 → 39.23 |
| C | 1 | 0.718 → 0.704 | 273.5 → 273.5 | 0.097 → 0.095 | 1.04 → 1.03 | 4.45 → 4.37 |
| C | 4 | 0.778 → 0.770 | 275.4 → 275.4 | 0.037 → 0.037 | 1.54 → 1.52 | 5.17 → 5.11 |
| C | 8 | 0.884 → 0.907 | 281.2 → 281.0 | 0.032 → 0.032 | 2.98 → 2.95 | 7.33 → 7.23 |

## Alternate walking speeds

Change from 4.5 to 3.6 km/h every second request. Keep the
`walk_speed` station rule. Both binaries can already reuse vehicle
schedules. With eight clients paired CPU time changed by −0.5% to
+2.3%. Paired p95 rose on A and B and fell on C.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.175 → 0.168 | 73.7 → 73.7 | 0.108 → 0.104 | 1.39 → 1.36 | 3.33 → 3.25 |
| A | 4 | 0.215 → 0.216 | 77.8 → 77.8 | 0.040 → 0.040 | 1.87 → 1.86 | 4.24 → 4.27 |
| A | 8 | 0.242 → 0.243 | 83.5 → 83.8 | 0.028 → 0.027 | 2.22 → 2.22 | 5.13 → 5.15 |
| B | 1 | 0.730 → 0.728 | 254.5 → 254.8 | 0.576 → 0.569 | 7.37 → 7.23 | 17.55 → 17.26 |
| B | 4 | 1.028 → 1.015 | 264.8 → 264.9 | 0.226 → 0.227 | 11.75 → 11.69 | 25.78 → 26.20 |
| B | 8 | 1.105 → 1.107 | 274.7 → 275.4 | 0.142 → 0.142 | 13.88 → 13.77 | 32.05 → 32.00 |
| C | 1 | 0.798 → 0.789 | 271.9 → 271.9 | 0.133 → 0.133 | 2.03 → 2.07 | 4.14 → 4.15 |
| C | 4 | 0.837 → 0.841 | 273.8 → 273.8 | 0.042 → 0.042 | 2.44 → 2.45 | 4.93 → 4.92 |
| C | 8 | 0.875 → 0.886 | 279.0 → 278.8 | 0.028 → 0.029 | 2.80 → 2.84 | 6.40 → 6.23 |

## Keep the service and walking policy fixed

Use the same service date, interpolation rule and walking speed
throughout. The warmed service index is available before the first
round. With eight clients paired p95 rose by 1.3%, 1.7% and 4.8%.
The largest increase in paired CPU time was 1.3%.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.156 → 0.154 | 74.5 → 74.6 | 0.088 → 0.088 | 1.09 → 1.10 | 2.95 → 2.94 |
| A | 4 | 0.230 → 0.229 | 83.1 → 82.9 | 0.043 → 0.042 | 1.63 → 1.60 | 7.46 → 7.45 |
| A | 8 | 0.342 → 0.338 | 93.7 → 94.0 | 0.038 → 0.038 | 2.75 → 2.71 | 10.25 → 10.18 |
| B | 1 | 0.679 → 0.673 | 254.6 → 254.8 | 0.519 → 0.519 | 7.83 → 7.84 | 12.93 → 12.99 |
| B | 4 | 0.947 → 0.944 | 264.8 → 265.0 | 0.209 → 0.209 | 11.90 → 12.04 | 18.74 → 18.10 |
| B | 8 | 1.051 → 1.047 | 279.6 → 279.3 | 0.136 → 0.137 | 15.25 → 14.98 | 21.20 → 21.48 |
| C | 1 | 0.717 → 0.708 | 273.2 → 273.5 | 0.097 → 0.096 | 1.05 → 1.04 | 4.43 → 4.42 |
| C | 4 | 0.767 → 0.778 | 275.4 → 275.5 | 0.037 → 0.037 | 1.52 → 1.57 | 5.12 → 5.18 |
| C | 8 | 0.828 → 0.830 | 281.1 → 281.1 | 0.030 → 0.031 | 2.79 → 2.87 | 6.84 → 6.97 |

## Rotate independent clients

Repeat with `--clients 1 4 --passes 4 --repeats 4` and the default
rotation. Warm clients advance independently. All 9,840 responses
matched. In the first group use the 24 fixed-speed requests. For the
last two groups use the [calendar workloads](concurrent-routing.md#read-calendars-during-a-replacement)
with eight calls alternating between two dates and nine calls including
one different date respectively.

### One service and speed

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.377 → 0.413 | 76.8 → 76.8 | 0.218 → 0.250 | 1.23 → 1.35 | 7.11 → 8.00 |
| A | 4 | 0.823 → 0.837 | 93.7 → 92.5 | 0.160 → 0.162 | 4.79 → 4.81 | 24.58 → 25.43 |
| B | 1 | 1.046 → 1.028 | 255.7 → 255.8 | 0.755 → 0.739 | 7.40 → 7.36 | 13.46 → 13.28 |
| B | 4 | 1.411 → 1.452 | 265.2 → 264.7 | 0.281 → 0.292 | 10.87 → 11.30 | 18.58 → 19.83 |
| C | 1 | 0.928 → 0.921 | 274.1 → 274.2 | 0.187 → 0.187 | 1.15 → 1.15 | 4.72 → 4.71 |
| C | 4 | 1.122 → 1.130 | 280.1 → 282.0 | 0.093 → 0.094 | 3.19 → 3.48 | 8.77 → 8.90 |

### Alternating dates with overnight routing

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.729 → 0.700 | 82.5 → 82.6 | 0.565 → 0.540 | 15.18 → 14.77 | 24.02 → 22.87 |
| A | 4 | 0.936 → 0.643 | 98.4 → 91.5 | 0.194 → 0.180 | 22.79 → 19.97 | 33.04 → 31.22 |
| B | 1 | 2.278 → 2.177 | 310.6 → 310.5 | 1.795 → 1.626 | 55.92 → 49.56 | 64.90 → 63.37 |
| B | 4 | 2.706 → 1.881 | 310.5 → 310.7 | 0.639 → 0.521 | 75.90 → 62.45 | 95.66 → 75.83 |
| C | 1 | 1.521 → 1.556 | 283.1 → 283.4 | 0.669 → 0.712 | 18.11 → 19.35 | 38.55 → 43.84 |
| C | 4 | 1.541 → 1.449 | 304.2 → 302.2 | 0.203 → 0.202 | 22.85 → 22.15 | 47.76 → 45.00 |

### One different date with overnight routing

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.341 → 0.340 | 79.8 → 80.0 | 0.239 → 0.236 | 4.39 → 4.38 | 23.80 → 23.25 |
| A | 4 | 0.650 → 0.448 | 96.2 → 97.4 | 0.137 → 0.106 | 8.60 → 7.57 | 34.35 → 30.44 |
| B | 1 | 1.036 → 1.018 | 302.9 → 303.3 | 0.740 → 0.734 | 13.43 → 13.46 | 51.52 → 50.30 |
| B | 4 | 1.498 → 1.320 | 319.2 → 309.9 | 0.306 → 0.301 | 19.59 → 20.05 | 79.55 → 78.12 |
| C | 1 | 1.189 → 1.165 | 283.0 → 283.2 | 0.468 → 0.462 | 6.67 → 6.57 | 36.65 → 36.76 |
| C | 4 | 1.337 → 1.231 | 307.5 → 297.4 | 0.147 → 0.128 | 9.83 → 8.38 | 45.59 → 41.91 |

With four independent clients and alternating anchors, paired CPU
time fell by 34.9%, 31.5% and 7.7%. Paired p95 fell by 10.5%, 22.5%
and 5.1%. With one different date on C, warm elapsed time changed
from 0.147 to 0.128 s. On A that group's median peak RSS increased
from 96.2 to 97.4 MiB.

## Extend the fixed-policy control

With a fixed service, the first four-client comparison showed a
higher median p95 on all three graphs. Keep every input and repeat
with `--clients 1 4 --passes 24 --repeats 6`. The table shows medians
of six processes. All 43,200 responses matched.

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1.139 → 1.184 | 76.9 → 76.8 | 1.013 → 1.026 | 1.08 → 1.13 | 6.02 → 6.31 |
| A | 4 | 2.036 → 2.056 | 95.6 → 94.8 | 0.479 → 0.482 | 1.84 → 1.86 | 9.20 → 9.18 |
| B | 1 | 4.517 → 4.586 | 255.7 → 255.9 | 4.378 → 4.441 | 7.19 → 7.31 | 13.40 → 13.66 |
| B | 4 | 8.207 → 8.187 | 267.4 → 268.2 | 2.058 → 2.054 | 13.56 → 13.54 | 24.83 → 24.13 |
| C | 1 | 1.506 → 1.493 | 274.1 → 274.3 | 0.824 → 0.818 | 1.10 → 1.10 | 4.42 → 4.39 |
| C | 4 | 2.039 → 2.056 | 281.5 → 280.8 | 0.332 → 0.336 | 1.60 → 1.64 | 6.47 → 6.46 |

At four clients the changes in the median p95 were −0.02, −0.70
and −0.01 ms. Paired p95 changed by −0.5%, −1.8% and +0.2%. With
one client the median p95 still rose on A and B. These results do
not establish equal latency for an already resident service.

## Check the native journey interface

Run [the journey comparison](../measurements.md#compare-native-journeys)
with 96 pairs per graph, three passes and four process pairs. Compare
the serial stream separately from HTTP. All 6,912 replies matched.
First reply includes startup and graph loading. The last two columns
cover replays.

| Graph | CPU s | Wall s | Peak MiB | First reply ms | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.389 → 0.393 | 0.408 → 0.413 | 75.2 → 75.1 | 32.8 → 33.4 | 0.717 → 0.714 | 1.542 → 1.532 |
| B | 1.957 → 2.001 | 2.019 → 2.064 | 255.1 → 255.3 | 107.6 → 111.8 | 6.872 → 6.641 | 9.960 → 9.022 |
| C | 0.484 → 0.486 | 0.507 → 0.509 | 270.6 → 270.6 | 117.0 → 119.1 | 0.768 → 0.726 | 2.607 → 2.238 |

In this test replay p95 fell on all three graphs. CPU time and time
to first reply rose on all three. Service preparation can be shared
only when requests overlap. Measure separate requests and simultaneous
misses before choosing a resource budget.
