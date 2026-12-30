# Finish routing after a thread start fails

An application may have a [routing budget](../installation.md#share-routing-threads)
and still encounter a stricter system limit. The [kernel helper](../../crates/kernel/src/sys.rs)
starts only a prefix of the requested workers if one creation attempt
fails. It makes no further attempts in that group. The caller collects
the work already started and runs the rest, preserving order.

The worker claims its state **inside** the new thread. Until that
point the caller still owns it, including a borrowed mutable slice.
A panic in a computation still propagates. The caller never reruns
that computation.

## Reproduce the refusal

With the pinned toolchain at the repository root, run

```sh
. ./scripts/env.sh
cargo test --locked -p viafold-kernel --lib sys::tests
cargo test --locked --test reference --test cancellation --test streets \
    --test journey_matrix --test frequency_wait
```

The [tests](../../crates/kernel/src/sys/tests.rs) start zero through
four auxiliary threads for five jobs. The injected refusal is an
I/O error. Check both temporary and permission errors, the number
of attempts, caller identity, state changes, job errors, panic
propagation and the order of returned values. The test makes no
change to the operating system's thread limit.

For a separate end-to-end check, use two disposable copies of the
candidate. In the first, return `ErrorKind::WouldBlock` in the
closure passed to `dispatch` instead of starting any threads. In
the second, start the first auxiliary thread normally and return
that error on the next attempt in each group. Leave the HTTP
workers untouched. The test injection is absent from the shipped
binary.

In each copy, run the five integration suites above and the
kernel library tests with `-- --skip sys::tests`. All 54 integration
tests and 281 other kernel tests passed. On three separate networks
the [worker and chunk checks](point-access.md) matched all 46,872
positions, including 16,740 missing results and 729 zeros, under
each of three configurations. The requests used one, four or
eight workers. The reference used one. Check repeated origins,
unlinked destinations, unsorted percentiles and the departure one
second after the first sample, then repeat the original time.

## Check normal operation

On 30 December 2026 compare `19a00d1` with `6f8e3c8` on
[the same host](concurrent-routing.md#workload). Use the same
three [format 8 graphs](graph-admission.md#match-the-requests-and-resources).
Build with the locked release profile, HTTP enabled and file
exports disabled. The binaries occupy 9,977,328 and 9,951,680
bytes. Exclude compilation and graph construction. Use six
alternating process pairs per row. Show earlier and later medians
separately. For percentages take the median of within-pair changes.

[Native comparisons](../measurements.md#compare-native-routers)
matched 66,764 positions under each of three strategies. Repeat
the 46,872 positions above with the unmodified candidate.
Compare [journeys](../measurements.md#compare-native-journeys)
in both directions. Each process runs three passes through
96 calls. All 5,184 candidate replies matched. Found and Neither
count a single pass. The first call includes loading. Warm p95
covers the two replays. CPU, peak RSS and wall time cover the
process lifetime.

| Graph | Found | Neither | CPU s | Peak MiB | Wall s | First ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 86 | 10 | 0.403 → 0.413 | 75.4 → 75.4 | 0.422 → 0.434 | 34.0 → 35.9 | 1.62 → 1.63 |
| B | 92 | 4 | 1.808 → 1.807 | 256.3 → 256.4 | 1.871 → 1.869 | 111.4 → 112.2 | 8.56 → 9.69 |
| C | 89 | 7 | 0.439 → 0.435 | 270.6 → 270.7 | 0.464 → 0.461 | 120.5 → 120.6 | 1.77 → 1.75 |

Use the stream for two passes of the following matrices. A pass
uses distinct requests. Give every matrix one departure,
percentiles 10, 50 and 90 and seed 91. Allow three rides and 120
minutes total.

| Panel | Matrices | Origins × destinations | Workers | Walk min | Speed km/h | Window min | Draws/min |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| wide | 3 | 4 × 4 | 1 | 120 | 12 | 1 | 1 |
| window | 4 | 12 × 12 | 4 | 20 | 4.5 | 12 | 2 |
| streets | 5 | 12 × 12 | 4 | 8 | 3.6 | 1 | 1 |

All 864 matrix replies across the two binaries matched, including
the order of the rows. Load ends with the first inventory. First
measures the next call, the first complete matrix. All panels use
transit. The short walk in the third panel limits street access.

| Graph | Panel | CPU s | Wall s | Peak MiB | Load ms | First ms | CPU change |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | wide | 0.432 → 0.412 | 0.434 → 0.414 | 72.0 → 72.2 | 26.6 → 28.0 | 70.5 → 68.9 | -4.4% |
| B | wide | 0.862 → 0.856 | 0.865 → 0.859 | 255.1 → 255.2 | 88.0 → 88.3 | 134.1 → 134.3 | -1.0% |
| C | wide | 1.099 → 1.071 | 1.101 → 1.073 | 272.6 → 272.7 | 110.5 → 114.6 | 495.9 → 477.3 | -0.8% |
| A | window | 0.274 → 0.272 | 0.138 → 0.136 | 72.3 → 72.3 | 35.7 → 34.6 | 16.0 → 15.8 | -1.2% |
| B | window | 12.157 → 12.543 | 3.409 → 3.523 | 274.2 → 274.2 | 136.8 → 144.9 | 357.5 → 376.7 | +2.4% |
| C | window | 0.802 → 0.782 | 0.636 → 0.620 | 269.7 → 269.9 | 122.1 → 124.6 | 416.8 → 396.8 | -4.0% |
| A | streets | 0.089 → 0.089 | 0.059 → 0.060 | 71.6 → 71.7 | 31.3 → 31.8 | 3.5 → 3.4 | +0.9% |
| B | streets | 0.608 → 0.628 | 0.312 → 0.318 | 261.9 → 262.8 | 109.4 → 108.9 | 19.8 → 20.1 | +2.0% |
| C | streets | 0.209 → 0.203 | 0.170 → 0.165 | 268.8 → 269.1 | 122.1 → 119.1 | 6.0 → 5.7 | -0.8% |

## Send bursts through four workers

Use [the six requests](concurrent-routing.md#workload) on each
graph. Issue the same request on all 32 clients at once. Start
the next round when all clients have checked their replies. Reserve
four HTTP workers, ten total routing threads and 28 waiting places
with an eight-second queue deadline. Each request asks for eight
threads. The [shared budget](../../src/parallelism.rs) limits the
number it can actually use.

Set `BASE` and `NEXT` to the two release executables. To run
a smaller public example with the same concurrency options,
start at the repository root and use

```sh
set -eu
work=$(mktemp -d)
mkdir "$work/input"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$work/input"
"$NEXT" build "$work/input" "$work/demo.viafold"
cat > "$work/mixed.ndjson" <<'NDJSON'
{"op":"matrix","date":20260715,"departures_s":[28500,28800,28500],"origins":[[-77.05,38.9],[-77.04,38.905],[0,0],[-77.05,38.9]],"destinations":[[-77.04,38.905],[-77.03,38.91]],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2,"threads":8}}
NDJSON
cat examples/deadlines.ndjson >> "$work/mixed.ndjson"
uv run --no-project --python 3.13 python -IB scripts/compare_http.py \
    "$work/demo.viafold" "$work/mixed.ndjson" --baseline "$BASE" --binary "$NEXT" \
    --synchronize-clients --by-operation --workers 4 --routing-threads 10 \
    --clients 32 --max-queued 28 --queue-timeout-ms 8000 --passes 64 --repeats 6
```

All 2,340 replies in this example matched. Use the larger inputs for resource
measurements. Start ends at the listening announcement. First pass
is the serial reference. CPU and peak RSS include both. Warm time
includes synchronization. Per-request latency starts after the
client barrier. Each pair uses fresh processes. No client retries.

Across the six pairs with 64 warm passes all 14,040 replies matched,
including the serial references. Changes in the last table compare
observations **within each pair**. A ratio of separate medians can
give a different result.

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 54.3 → 50.4 | 108.2 → 122.4 | 180.41 → 182.23 |
| B | 32 | 153.5 → 155.1 | 265.4 → 251.5 | 927.84 → 931.64 |
| C | 32 | 187.8 → 185.3 | 891.4 → 915.4 | 852.46 → 833.68 |

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 7.283 → 7.255 | 99.6 → 98.4 | 0.974 → 1.007 | 38.72 → 39.07 | 139.72 → 141.48 |
| B | 32 | 48.071 → 48.330 | 316.8 → 314.9 | 6.342 → 6.546 | 263.15 → 271.46 | 697.40 → 713.66 |
| C | 32 | 28.613 → 28.654 | 302.8 → 301.3 | 3.733 → 3.726 | 51.14 → 51.14 | 701.15 → 694.13 |

| Graph | Clients | CPU | Peak | All p95 | Matrix p95 | Depart p95 | Arrive p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | +1.2% | +0.4% | +7.5% | +2.5% | +10.3% | +1.2% |
| B | 32 | -0.1% | -0.4% | +0.9% | +1.6% | -1.7% | +2.1% |
| C | 32 | -0.4% | -0.2% | -2.4% | -0.5% | -2.5% | -2.7% |

## Limit auxiliary workers

Run four pairs with 32 warm passes per graph. Compare the earlier
release with each instrumented copy separately. The two test
binaries each occupy 9,947,744 bytes. All 4,752 replies per
experiment matched. The limits below apply per group of kernel
jobs. The four HTTP workers are available in every run.

### Refuse every auxiliary worker

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 39.8 → 38.6 | 93.9 → 145.3 | 175.33 → 222.91 |
| B | 32 | 156.9 → 152.1 | 254.3 → 433.3 | 949.30 → 1430.28 |
| C | 32 | 188.7 → 206.3 | 914.0 → 999.2 | 873.99 → 1424.96 |

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 3.406 → 2.438 | 97.6 → 85.8 | 0.436 → 0.575 | 32.63 → 47.15 | 134.06 → 173.26 |
| B | 32 | 24.381 → 20.143 | 315.4 → 295.3 | 3.225 → 4.902 | 254.78 → 410.27 | 744.15 → 1077.45 |
| C | 32 | 14.107 → 10.699 | 301.8 → 286.4 | 1.706 → 2.383 | 37.77 → 49.38 | 642.25 → 1082.92 |

With no auxiliary workers, the median paired CPU change ranged
from −24.8% to −16.0%. The median paired p95 change ranged from
+44.4% to +68.5%. The requests still completed before the deadlines
in this trial. A different workload may time out.

### Permit the first auxiliary worker

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 44.2 → 42.8 | 94.2 → 102.2 | 155.84 → 153.35 |
| B | 32 | 156.5 → 154.7 | 244.4 → 310.7 | 1035.21 → 917.23 |
| C | 32 | 207.9 → 212.0 | 943.7 → 955.1 | 851.26 → 932.81 |

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 3.217 → 2.848 | 97.7 → 95.5 | 0.400 → 0.398 | 30.32 → 32.38 | 121.09 → 119.92 |
| B | 32 | 23.897 → 23.087 | 321.2 → 311.9 | 3.225 → 3.244 | 253.60 → 267.93 | 775.11 → 673.42 |
| C | 32 | 14.105 → 13.322 | 299.1 → 300.9 | 1.694 → 1.714 | 37.18 → 39.84 | 615.51 → 709.01 |

With at most one auxiliary worker the paired p95 changes were
+11.8%, −12.3% and +15.2%. Thread availability affects both
service time and time spent in the queue. These experiments
check that the work is still correct under partial availability.
They do not determine the best limits for another deployment.

## Repeat the increases

Start with the candidate. Keep the table columns in revision order.
For B, compare eight more process pairs. Use four passes of the
journeys and two of each parallel matrix panel. All 3,072 candidate
journey replies and 288 matrix replies across the two binaries
matched.

| Graph | Found | Neither | CPU s | Peak MiB | Wall s | First ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| B | 92 | 4 | 2.316 → 2.376 | 256.2 → 256.3 | 2.399 → 2.459 | 109.8 → 112.7 | 8.34 → 9.03 |

| Graph | Panel | CPU s | Wall s | Peak MiB | Load ms | First ms | CPU change |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B | window | 12.326 → 12.586 | 3.471 → 3.538 | 274.4 → 276.1 | 148.2 → 139.3 | 366.4 → 378.0 | +2.2% |
| B | streets | 0.586 → 0.585 | 0.306 → 0.301 | 262.0 → 262.1 | 107.1 → 106.6 | 20.6 → 19.9 | -0.5% |

The higher p95 on B repeated for journeys. A [single route](../../src/search.rs)
uses [one origin](../../crates/kernel/src/itinerary/options.rs).
The [worker count](../../crates/kernel/src/street/router.rs) is
bounded by the number of origins. That job takes the existing
serial path, without starting an auxiliary thread or locking a
job slot. The result warrants profiling the two binaries separately.
In the parallel window the paired CPU increase on B also repeated,
at +2.2% after +2.4%. For the shorter walks it changed direction.

For A, repeat the 32-client comparison with ten more pairs and 64
warm passes. All 7,800 replies matched.

| Graph | Clients | Start ms | First pass ms | p99 ms |
| --- | ---: | ---: | ---: | ---: |
| A | 32 | 51.9 → 52.7 | 106.8 → 102.6 | 175.39 → 171.28 |

| Graph | Clients | CPU s | Peak MiB | Warm s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 7.126 → 7.065 | 99.7 → 100.2 | 0.931 → 0.925 | 36.44 → 36.67 | 138.02 → 136.18 |

The earlier mixed p95 increase on A did not repeat. The p95
for departures alone changed from 175.39 to 171.28 ms in this
second comparison. These measurements cover a single host.
Repeat on the intended hardware before changing concurrency limits.
