# Paired itinerary migration

Compare `4722ac2` with `c5478dc` on 29 December 2026. Start with
[what can change](../accuracy.md#migrate-paired-itinerary-callers)
and the [Rust migration](../advanced.md#choose-the-rust-itinerary-search).
The old Rust functions and their fallback have been removed. The public
engine already used the passenger search.

The host ran macOS ARM64, Rust 1.97.1 and Python 3.13 with ten logical
CPUs and 24 GiB. Keep [the same saved graphs](../measurements.md#compare-compact-journey-rows)
throughout. A, B and C occupy 50.0, 168.3 and 216.1 MiB. Compile
the release drivers before timing. Each repetition launches a fresh
process per version. Alternate the order. The arrows show the median
of each version, before and after the migration. CPU, wall time and
peak resident memory cover the whole process including checks.

## Reconstruct the same pairs

Use the [scheduled itinerary workload](../measurements.md#prepare-scheduled-itineraries)
and the four policies in the migration guide. Include the price of
2.50 per boarding and a 5.00 cap on priced calls. Use a zero margin
by default and a separate one-minute margin on A. Allow 100,000
labels per departure for the margin search. Use the walking tie
preference only on the unpriced fastest search on A. The drivers
occupy 2,093,360 and 1,828,352 bytes.

Compare all pairs with one and four workers. Check the first response
of each timed process against its own version. Then measure four pairs
of processes with four workers, one graph load and four batches of
120 pairs each. Time the load and first batch separately. Warm time
is the median of the final three batches within each process.

| Workload | CPU s | Wall s | Peak MiB | Load ms | First batch ms | Warm batch ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A fastest | 1.215 → 1.154 | 0.356 → 0.338 | 76.4 → 79.9 | 37.3 → 38.4 | 73.61 → 92.80 | 77.38 → 55.57 |
| A priced fastest | 1.421 → 1.144 | 0.411 → 0.336 | 79.3 → 79.6 | 39.1 → 40.1 | 88.10 → 95.00 | 91.72 → 53.75 |
| A routes | 1.442 → 1.177 | 0.411 → 0.346 | 78.1 → 80.3 | 39.2 → 39.5 | 87.15 → 96.42 | 92.09 → 57.90 |
| A priced routes | 1.471 → 1.265 | 0.426 → 0.370 | 79.9 → 81.1 | 40.0 → 39.9 | 89.96 → 98.68 | 96.01 → 60.20 |
| A routes, 60 s margin | 1.722 → 1.536 | 0.492 → 0.452 | 81.1 → 80.9 | 44.5 → 45.3 | 106.35 → 124.98 | 107.89 → 73.30 |
| B fastest | 4.064 → 3.975 | 1.188 → 1.154 | 264.0 → 264.2 | 140.8 → 127.4 | 264.06 → 254.25 | 240.83 → 241.01 |
| B priced fastest | 3.932 → 3.972 | 1.142 → 1.155 | 263.8 → 264.1 | 128.1 → 128.6 | 250.72 → 252.13 | 237.79 → 240.94 |
| B routes | 4.115 → 4.085 | 1.192 → 1.184 | 264.8 → 263.7 | 128.1 → 129.5 | 265.99 → 259.01 | 244.87 → 244.22 |
| B priced routes | 4.193 → 4.295 | 1.223 → 1.253 | 264.7 → 265.1 | 138.3 → 130.9 | 270.78 → 265.62 | 252.74 → 254.52 |
| C fastest | 1.510 → 1.452 | 0.540 → 0.513 | 272.5 → 271.6 | 169.7 → 159.3 | 102.76 → 100.70 | 82.15 → 82.21 |
| C priced fastest | 1.774 → 1.724 | 0.620 → 0.608 | 272.1 → 272.6 | 181.5 → 187.6 | 123.98 → 115.07 | 99.29 → 98.47 |
| C routes | 1.789 → 1.766 | 0.632 → 0.620 | 272.1 → 272.1 | 184.0 → 188.4 | 129.80 → 116.46 | 99.87 → 98.35 |
| C priced routes | 1.472 → 1.444 | 0.526 → 0.509 | 272.7 → 271.9 | 157.0 → 156.8 | 115.16 → 99.59 | 78.43 → 79.07 |

A now builds the passenger index on the first batch. Its repeated
batches took 28–41% less time. The first unpriced fastest batch took
26% longer and peak RSS grew by 3.5 MiB. The previous adapter on B
and C already used the passenger index. On B, priced route groups
used 2.4% more CPU. Small changes across these short runs may reflect
host variation. A single batch is a different workload from sustained
reuse.

## Check the sampled fare matrix

Repeat the [fare matrix panel](../measurements.md#prepare-a-fare-matrix)
with five pairs of processes per worker count, with and without a
fare structure. Compare every result with the previous implementation.
Use separate calls on the earlier kernel for priced reference cells.
The drivers occupy 1,571,136 and 1,571,344 bytes. The table shows
the priced runs. Load includes reading the points and setting up the
fare structure. Each process prepares one batch per cap. Report the
medians for preparation, the first window at each cap and the two
subsequent windows per cap.

| Network | Workers | CPU s | Wall s | Peak MiB | Load ms | Prepare ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.061 → 0.060 | 0.063 → 0.062 | 72.7 → 72.7 | 22.9 → 23.1 | 1.04 → 1.08 | 2.86 → 2.75 | 2.20 → 2.06 |
| A | 4 | 0.068 → 0.065 | 0.044 → 0.042 | 87.2 → 84.6 | 23.6 → 23.6 | 1.11 → 1.18 | 1.19 → 1.08 | 0.76 → 0.69 |
| B | 1 | 1.545 → 1.843 | 1.550 → 1.846 | 261.8 → 259.5 | 92.3 → 98.5 | 4.52 → 5.54 | 207.74 → 241.39 | 202.30 → 257.18 |
| B | 4 | 2.149 → 2.223 | 0.900 → 0.920 | 298.0 → 290.2 | 125.7 → 128.6 | 6.60 → 6.68 | 102.00 → 105.23 | 106.00 → 110.98 |
| C | 1 | 0.143 → 0.143 | 0.145 → 0.144 | 281.4 → 281.1 | 102.9 → 103.8 | 3.17 → 3.09 | 1.98 → 1.87 | 1.46 → 1.33 |
| C | 4 | 0.160 → 0.157 | 0.140 → 0.138 | 322.9 → 322.4 | 107.7 → 106.7 | 3.25 → 3.20 | 1.51 → 1.53 | 0.53 → 0.51 |

The driver checked 38,880 values across the two versions including
the unpriced controls. The 972 distinct priced positions included 469
nulls. Repeating the first departure after a different window returned
the same rows. The new implementation collects final times from the
alighting list and never allocates a parent chain for itineraries.
A smaller temporary structure need not lower the peak of a process
that also loads the graph.

B needs a closer look. With four workers the peak fell 7.8 MiB but
CPU time rose 3.4%. With one worker CPU time rose 19%. The individual
processes also varied. The earlier CPU times ranged from 1.41 to
1.84 seconds and the new ones from 1.45 to 1.85 seconds. Retain these
results when testing the follow-up.

## Control for changes to individual journeys

Use the [native journey panel](../measurements.md#compare-native-journeys)
with four pairs of fresh processes, 96 queries per network and three
passes per process. The HTTP-enabled release binaries used as streams
occupy 9,455,024 and 9,419,760 bytes. All responses matched. The first
reply here includes startup and loading. Warm quantiles cover replays.

| Network | CPU s | Wall s | Peak MiB | Startup and first ms | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.397 → 0.395 | 0.416 → 0.415 | 74.9 → 75.1 | 34.1 → 34.3 | 0.729 → 0.722 | 1.521 → 1.536 |
| B | 1.965 → 1.965 | 2.028 → 2.026 | 254.7 → 254.8 | 109.5 → 109.8 | 6.361 → 6.378 | 8.298 → 8.428 |
| C | 0.507 → 0.488 | 0.533 → 0.511 | 270.2 → 270.4 | 122.9 → 120.7 | 0.753 → 0.721 | 2.275 → 2.212 |

Changes in the warm p95 on A and B went in the opposite direction
to C. This control does not demonstrate a consistent speedup.

## Advance a sampled frequency clock

Compare `4722ac2` with `7e6907f` using five further process pairs
per configuration. The priced matrix driver grew from 1,571,136 to
1,571,424 bytes. Graphs stayed unchanged. Jump directly to the first
departure that allows boarding and retain that vehicle's offset.
[Compare the calculation with individual departures](../../crates/kernel/src/transit/mcraptor/tests.rs)
on both sides of each boundary. Use the same seeds and windows as above.
All 38,880 values matched including the unpriced controls and nulls.

| Network | Workers | CPU s | Wall s | Peak MiB | Load ms | Prepare ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.060 → 0.055 | 0.061 → 0.057 | 72.7 → 72.5 | 22.1 → 22.2 | 1.03 → 1.02 | 2.74 → 2.52 | 2.13 → 1.89 |
| A | 4 | 0.068 → 0.063 | 0.044 → 0.042 | 87.1 → 84.8 | 23.6 → 23.5 | 1.14 → 1.15 | 1.16 → 1.07 | 0.74 → 0.66 |
| B | 1 | 1.448 → 0.936 | 1.451 → 0.938 | 261.8 → 259.5 | 87.1 → 86.5 | 4.51 → 4.28 | 196.40 → 116.56 | 203.15 → 115.59 |
| B | 4 | 2.231 → 1.397 | 0.927 → 0.617 | 297.8 → 290.3 | 130.1 → 128.2 | 6.75 → 6.78 | 101.89 → 60.14 | 109.72 → 58.95 |
| C | 1 | 0.145 → 0.144 | 0.147 → 0.145 | 281.4 → 281.1 | 105.6 → 105.1 | 3.07 → 3.11 | 1.95 → 1.82 | 1.40 → 1.30 |
| C | 4 | 0.159 → 0.155 | 0.138 → 0.137 | 322.9 → 322.4 | 105.6 → 105.7 | 3.19 → 3.11 | 1.57 → 1.55 | 0.51 → 0.49 |

On B the warm batch took 43% less time with one worker and 46% less
with four. Whole-process CPU time fell by 35% and 37% respectively.
The change matters most when many vehicles have already departed.
On C the one-worker preparation and first batch took slightly longer.

Repeat the individual journey control with the same four process
pairs and three passes. The later binary occupies 9,420,016 bytes.
All replies matched again.

| Network | CPU s | Wall s | Peak MiB | Startup and first ms | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.378 → 0.388 | 0.402 → 0.431 | 74.8 → 75.2 | 34.5 → 35.2 | 0.690 → 0.690 | 1.502 → 1.502 |
| B | 1.959 → 1.991 | 2.022 → 2.056 | 254.8 → 255.1 | 115.5 → 111.8 | 6.319 → 6.509 | 8.342 → 8.591 |
| C | 0.489 → 0.485 | 0.513 → 0.511 | 270.2 → 270.5 | 120.0 → 119.9 | 0.725 → 0.729 | 2.231 → 2.223 |

The warm p95 remained unchanged on A, rose by 0.249 ms on B and
fell by 0.008 ms on C. The first call on A and the warm tail on B
remain open costs. A smaller peak on the fare workload does not
predict a lower peak on individual journeys.
