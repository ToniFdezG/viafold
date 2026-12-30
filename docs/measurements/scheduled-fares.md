# Sharing scheduled fare clocks

When several callers price journeys at the same time, each
can choose a different calendar, mode or fare cap. A scheduled
search needs a list of active trips in the original order and
a way to skip departures that are too early. The
[departure index](../../crates/kernel/src/transit/mcraptor/timetable/departures.rs)
keeps the original clocks in the graph and shares bounds across
all workers in one batch. The [boarding offers](../../crates/kernel/src/transit/mcraptor/scheduled/offers.rs)
belong to one worker. Only trips with a boarding at the last
visit to a stop need an offer.

For eight readers running nine priced matrices each on
[three networks](#repeat-fare-queries-on-three-networks), the
new layout saved 12.1–16.6 MiB of peak resident memory per
process. On a longer run one network showed a higher p95 that
[changed with process order](#vary-the-order-within-each-series).
On another, the one-reader median consistently rose by 0.06 ms.
Keep batch length and the number of simultaneous readers in the
comparison.

## Reproduce the workload

Use the [generator](../../scripts/make_schedules.py) and the
[reader example](../../examples/measure_schedules.rs) from this
checkout. These synthetic inputs require no downloads. In a
shell at the repository root, run

```sh
set -eu
. ./scripts/env.sh
work=$(mktemp -d)
uv run --no-project --python 3.13 python -B scripts/make_schedules.py \
    "$work/input" 4096 --overtake
cargo build --locked --release --no-default-features --features http --bin viafold
cargo build --locked --release --no-default-features --example measure_schedules
target/release/viafold build "$work/input" "$work/grid.viafold"
reader=target/release/examples/measure_schedules
"$reader" "$work/grid.viafold" separate 1 1 28500 >"$work/reference"
"$reader" "$work/grid.viafold" batch 8 1 28500 >"$work/batch"
cmp "$work/reference" "$work/batch"
```

This creates a 32-stop service on the bundled street grid.
Divide 16 hours by the number of trips and discard the fractional
second to set the headway. Arrivals are one minute apart on
each trip. With `--overtake`, the first trip of each pair
waits one second longer than the headway at every intermediate
stop. The second vehicle departs one second earlier at those
stops. Both the dwell and the reversal matter. Omit the option
for identical arrival and departure clocks. Use 1 to 8,192
trips and at least 977 with overtaking.

The example takes a saved graph, `batch` or `separate`, the
number of readers (1 to 16), repeats (1 to 10) and the starting
second (0 to 57,600). Each reader has one worker. It shares
the graph and fare policy with its peers. A batch reuses the
selected timetable and walking access. Separate calls rebuild
the query for each departure. Timings on standard error use
nanoseconds. Each reader reports the time to prepare a batch
and the time to run each matrix. Load includes policy creation.
The program verifies equal results across readers and prints
one reader's minutes on standard output, with `-1` for missing
results and `0` for a reachable zero.

On 15 July 2026 vary the cap over 2.49, 2.50 and 5.00 for a
2.50 charge without discounted transfers. For each cap run
the starting second, 817 seconds later and the original start
again. Repeat this triple before changing the cap. Use four
origins at positions 0, 1, 2 and 0, three destinations at
0, 16 and 31, percentiles 10, 50 and 90, two minutes with
two draws per minute, seed 1729, two rides, up to 12 minutes
walking at 3.6 km/h and one hour in total. The result has
324 cells per reader per repeat.

## Compare two revisions

Compare `18dd04e` with `01935e4` using the same Rust example.
Set `EARLIER` and `LATER` to the two local checkout paths.
Use separate build directories and the graph above. Run from
the checkout containing the example.

```sh
build_scheduled_reader() (
    set -eu
    checkout=$1
    output=$2
    cargo build --locked --release --manifest-path "$checkout/Cargo.toml" \
        --target-dir "$output" -p viafold-kernel
    rustc --edition 2024 -O -C lto=thin \
        --extern "viafold_kernel=$output/release/libviafold_kernel.rlib" \
        -L "dependency=$output/release/deps" examples/measure_schedules.rs \
        -o "$output/measure_schedules"
)
build_scheduled_reader "$EARLIER" "$work/earlier"
build_scheduled_reader "$LATER" "$work/later"
for revision in earlier later
do
    "$work/$revision/measure_schedules" "$work/grid.viafold" batch 8 1 28500 \
        >"$work/$revision/cells"
    cmp "$work/reference" "$work/$revision/cells"
done
```

## Vary density and departure order

On 30 December 2026 use [the same host](concurrent-routing.md#workload)
as the concurrency measurements. Exclude compilation and graph
construction. The two drivers occupy 1,828,448 and 1,828,144
bytes. Alternate six pairs of fresh processes for each row.
Take medians of process CPU, wall time and peak resident memory
from each revision. Wall time includes loading, printing and
shutdown. Load and setup are elapsed times. For setup and matrix
time take the median within each process, then across processes.
The p95 is the nearest rank among all batch matrix calls per
revision, including the first one. Each process runs one repeat.
“Passing” means the adjacent departures reverse order.

| Start s | Trips | Readers | CPU ms | Wall ms | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 28500 | 96 | 1 | 2.96 → 2.79 | 3.68 → 3.53 | 2.80 → 2.78 | 0.15 → 0.15 | 0.016 → 0.014 | 0.107 → 0.098 | 0.148 → 0.137 |
| 28500 | 96 | 8 | 12.81 → 12.38 | 4.22 → 4.14 | 3.61 → 3.45 | 0.11 → 0.11 | 0.030 → 0.022 | 0.108 → 0.101 | 0.191 → 0.201 |
| 28500 | 1,024 | 1 | 3.12 → 2.38 | 3.69 → 2.97 | 3.44 → 3.40 | 0.21 → 0.22 | 0.054 → 0.024 | 0.179 → 0.083 | 0.195 → 0.095 |
| 28500 | 1,024 | 8 | 20.73 → 13.70 | 5.59 → 4.49 | 5.22 → 4.42 | 0.22 → 0.22 | 0.112 → 0.053 | 0.211 → 0.124 | 0.380 → 0.228 |
| 28500 | 1,024 passing | 1 | 3.24 → 2.39 | 3.86 → 3.02 | 3.51 → 3.51 | 0.22 → 0.22 | 0.089 → 0.024 | 0.177 → 0.081 | 0.195 → 0.093 |
| 28500 | 1,024 passing | 8 | 21.91 → 13.22 | 5.80 → 4.41 | 6.20 → 4.47 | 0.23 → 0.23 | 0.162 → 0.053 | 0.201 → 0.117 | 0.369 → 0.216 |
| 28500 | 4,096 | 1 | 6.04 → 3.07 | 6.70 → 3.76 | 5.38 → 5.38 | 0.59 → 0.59 | 0.224 → 0.071 | 0.458 → 0.101 | 0.496 → 0.116 |
| 28500 | 4,096 | 8 | 47.12 → 16.36 | 9.96 → 5.43 | 9.70 → 6.92 | 0.63 → 0.63 | 0.323 → 0.123 | 0.510 → 0.131 | 0.828 → 0.270 |
| 28500 | 4,096 passing | 1 | 6.62 → 3.10 | 7.31 → 3.76 | 5.61 → 5.56 | 0.60 → 0.60 | 0.437 → 0.072 | 0.459 → 0.097 | 0.504 → 0.111 |
| 28500 | 4,096 passing | 8 | 53.98 → 16.43 | 11.26 → 5.54 | 14.02 → 7.12 | 0.66 → 0.65 | 0.519 → 0.127 | 0.505 → 0.130 | 0.812 → 0.261 |

### Move the start time

Changing the starting second moves the boarding through the
order. A scan from the beginning has little to skip at second
zero. At second 55,199 it can encounter most trips before the
first eligible vehicle.

| Start s | Trips | Readers | CPU ms | Wall ms | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 96 | 1 | 2.14 → 2.16 | 2.76 → 2.81 | 2.79 → 2.77 | 0.11 → 0.11 | 0.012 → 0.010 | 0.066 → 0.067 | 0.076 → 0.076 |
| 0 | 96 | 8 | 11.86 → 11.72 | 4.04 → 4.00 | 3.58 → 3.46 | 0.11 → 0.11 | 0.031 → 0.025 | 0.094 → 0.096 | 0.180 → 0.175 |
| 0 | 4,096 passing | 1 | 4.02 → 2.98 | 4.66 → 3.63 | 5.63 → 5.62 | 0.60 → 0.56 | 0.389 → 0.069 | 0.101 → 0.093 | 0.117 → 0.106 |
| 0 | 4,096 passing | 8 | 29.67 → 15.99 | 7.75 → 5.48 | 13.99 → 7.17 | 0.65 → 0.66 | 0.508 → 0.118 | 0.138 → 0.126 | 0.167 → 0.264 |
| 55199 | 96 | 1 | 2.34 → 2.24 | 3.07 → 2.94 | 2.80 → 2.78 | 0.13 → 0.12 | 0.012 → 0.011 | 0.079 → 0.067 | 0.089 → 0.076 |
| 55199 | 96 | 8 | 12.90 → 11.75 | 4.28 → 4.10 | 3.57 → 3.47 | 0.11 → 0.11 | 0.032 → 0.024 | 0.105 → 0.095 | 0.195 → 0.191 |
| 55199 | 4,096 passing | 1 | 8.80 → 3.11 | 9.44 → 3.77 | 5.62 → 5.62 | 0.61 → 0.61 | 0.428 → 0.073 | 0.780 → 0.096 | 0.830 → 0.110 |
| 55199 | 4,096 passing | 8 | 75.11 → 15.93 | 14.33 → 5.50 | 14.02 → 7.19 | 0.67 → 0.67 | 0.506 → 0.126 | 0.842 → 0.125 | 1.325 → 0.249 |

Across these 216 processes both revisions
agreed with individual calls for all 314,928 returned cells,
including 69,984 missing and 52,488 zero-minute results.
Each reader checks the return to the original departure.
The individual calls use the same search code as their own
batch. The [literal comparison](../../crates/kernel/src/transit/mcraptor/scheduled/tests.rs)
checks the boarding algorithm separately, before percentile
reduction.

For eight readers and 4,096 trips with overtaking at 28,500 s,
peak RSS fell from 14.02 to 7.12 MiB and CPU from 53.98 to
16.43 ms. The same change at midnight cut CPU from 29.67 to
15.99 ms but raised p95 from 0.167 to 0.264 ms. On the
96-trip case at 28,500 s the increase was 0.010 ms.

### Reverse the first process

Start with the candidate and continue alternating for 24 pairs
in four settings. All 497,664 cells matched. Keep the results
in revision order.

| Start s | Trips | Readers | CPU ms | Wall ms | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 96 | 8 | 12.49 → 11.76 | 4.23 → 4.28 | 3.55 → 3.48 | 0.12 → 0.12 | 0.031 → 0.023 | 0.098 → 0.097 | 0.175 → 0.175 |
| 0 | 4,096 passing | 8 | 29.43 → 16.11 | 7.71 → 5.50 | 13.97 → 7.16 | 0.66 → 0.66 | 0.498 → 0.123 | 0.136 → 0.125 | 0.161 → 0.256 |
| 28500 | 96 | 8 | 12.61 → 11.87 | 4.11 → 4.00 | 3.59 → 3.47 | 0.11 → 0.11 | 0.030 → 0.024 | 0.104 → 0.098 | 0.194 → 0.189 |
| 28500 | 4,096 passing | 8 | 53.79 → 16.08 | 11.27 → 5.54 | 14.03 → 7.11 | 0.66 → 0.66 | 0.516 → 0.122 | 0.502 → 0.126 | 0.822 → 0.254 |

The small increase on the 96-trip service at second 28,500
did not repeat. The midnight increase with 4,096 trips did.
Separate the nine calls by cap and by position within each
triple. At midnight the p95 for the first matrix at the
middle cap changed from 0.172 to 0.280 ms. At the final cap,
the corresponding change was 0.153 to 0.149 ms. The next check
keeps both caps and changes their positions.

### Rotate the price caps

Change only the order in the example's `for cap` loop.
Use 4,096 trips with overtaking, eight readers and 24 process
pairs for each starting second and rotation. Start with the
earlier revision and alternate. These drivers occupy 1,825,112
and 1,824,824 bytes for both rotations. All 497,664 cells
agreed with individual calls in the corresponding order.

| Start s | Cap order | CPU ms | Wall ms | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 2.50, 5.00, 2.49 | 29.49 → 16.32 | 7.69 → 5.57 | 13.89 → 7.19 | 0.66 → 0.67 | 0.498 → 0.123 | 0.142 → 0.128 | 0.309 → 0.278 |
| 28500 | 2.50, 5.00, 2.49 | 54.45 → 16.37 | 11.41 → 5.54 | 13.89 → 7.22 | 0.64 → 0.65 | 0.507 → 0.125 | 0.515 → 0.126 | 0.840 → 0.277 |
| 0 | 5.00, 2.49, 2.50 | 29.85 → 16.18 | 7.97 → 5.67 | 13.95 → 7.04 | 0.67 → 0.68 | 0.518 → 0.122 | 0.136 → 0.122 | 0.299 → 0.285 |
| 28500 | 5.00, 2.49, 2.50 | 60.55 → 18.08 | 12.66 → 6.27 | 13.94 → 7.08 | 0.74 → 0.76 | 0.593 → 0.137 | 0.591 → 0.142 | 0.847 → 0.278 |

For the two rotations, p95 at midnight fell. In both, the
earlier revision had a higher p95 than with 2.49 first.
Per-call results still show some increases. At 2.50, the
p95 of the first call at that cap changed from 0.172 to
0.280 ms when second in the sequence, from 0.346 to 0.357 ms
when first and from 0.190 to 0.244 ms when last. Each value
covers 192 calls. Report the order when comparing the tail.
These trials cannot separate the cost of the first permitted
boarding from the effect of concurrent readers or earlier calls.

## Repeat fare queries on three networks

Repeat [the single-price workload](fare-policies.md#check-a-single-price-on-larger-networks)
on three independent [saved graphs](../measurements.md#compare-compact-journey-rows).
The release drivers for nine matrices occupy 1,797,432 and
1,796,184 bytes. Use the same three caps and departures,
matching policies on both sides and six alternating process
pairs per row. Here the number of routing workers varies as
well as the number of concurrent readers. Process totals are
in seconds. The other timing definitions match the synthetic
tables. All 116,640 priced and 23,328 unpriced cells matched,
including 56,280 and 2,664 missing values respectively.
The priced batches also matched
individual calls.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.045 → 0.043 | 0.046 → 0.044 | 69.3 → 67.9 | 20.8 → 20.8 | 0.96 → 0.50 | 1.89 → 1.85 | 3.93 → 3.86 |
| B | 1 | 1 | 0.322 → 0.310 | 0.324 → 0.313 | 251.8 → 247.9 | 90.5 → 88.4 | 5.24 → 3.78 | 18.31 → 19.46 | 59.88 → 56.99 |
| C | 1 | 1 | 0.132 → 0.131 | 0.134 → 0.132 | 267.5 → 265.7 | 102.9 → 102.8 | 3.02 → 2.36 | 1.34 → 1.47 | 2.14 → 2.27 |
| A | 1 | 4 | 0.053 → 0.051 | 0.039 → 0.037 | 70.9 → 69.0 | 23.2 → 23.0 | 1.11 → 0.59 | 0.78 → 0.75 | 1.62 → 1.58 |
| B | 1 | 4 | 0.413 → 0.404 | 0.235 → 0.231 | 259.6 → 255.8 | 110.9 → 111.8 | 7.11 → 5.30 | 7.58 → 7.67 | 22.28 → 19.96 |
| C | 1 | 4 | 0.137 → 0.135 | 0.129 → 0.127 | 268.2 → 266.6 | 105.1 → 104.9 | 3.16 → 2.47 | 0.46 → 0.49 | 0.82 → 0.87 |
| A | 8 | 1 | 0.504 → 0.450 | 0.109 → 0.103 | 93.3 → 78.7 | 42.1 → 43.6 | 3.18 → 1.66 | 5.06 → 4.59 | 11.82 → 11.71 |
| B | 8 | 1 | 4.424 → 4.276 | 0.755 → 0.728 | 313.2 → 296.6 | 182.7 → 177.4 | 14.18 → 9.07 | 42.30 → 42.37 | 122.38 → 120.40 |
| C | 8 | 1 | 0.424 → 0.396 | 0.181 → 0.174 | 289.0 → 276.9 | 130.5 → 128.5 | 5.96 → 4.63 | 2.23 → 2.27 | 4.42 → 4.32 |

For a single reader on B the median matrix took 1.15 ms
longer with one worker. On C the median was 0.13 ms higher.
In both cases preparation and whole-process wall time fell.
The median alone does not determine the total. With eight readers, CPU fell by 3.3–10.7%
and peak RSS by 12.1–16.6 MiB across these three graphs.

### Keep the batch for 90 matrices

Repeat each triple ten times before changing the cap. The
drivers occupy 1,796,280 and 1,795,992 bytes. Compare
1,049,760 priced cells across the six paired runs per row.
Every cell matched, including repeated and missing values.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.223 → 0.222 | 0.225 → 0.224 | 69.5 → 68.0 | 24.9 → 25.1 | 1.10 → 0.64 | 2.17 → 2.10 | 4.96 → 4.07 |
| B | 1 | 1 | 2.178 → 2.098 | 2.181 → 2.101 | 251.9 → 247.7 | 85.6 → 86.3 | 4.67 → 3.45 | 17.74 → 17.70 | 52.38 → 47.53 |
| C | 1 | 1 | 0.235 → 0.237 | 0.236 → 0.239 | 267.4 → 265.6 | 110.0 → 109.9 | 3.14 → 2.54 | 1.32 → 1.38 | 2.00 → 2.09 |
| A | 8 | 1 | 4.249 → 4.170 | 0.596 → 0.592 | 94.3 → 80.2 | 59.0 → 63.1 | 3.21 → 1.97 | 5.54 → 5.48 | 11.49 → 13.67 |
| B | 8 | 1 | 41.226 → 41.106 | 5.645 → 5.514 | 325.6 → 295.2 | 173.4 → 179.4 | 12.61 → 9.32 | 49.58 → 49.73 | 130.10 → 126.19 |
| C | 8 | 1 | 2.222 → 2.215 | 0.477 → 0.471 | 289.6 → 277.5 | 196.0 → 193.8 | 6.81 → 5.48 | 2.54 → 2.63 | 5.19 → 5.24 |

A's p95 with eight readers increased from 11.49 to
13.67 ms even though the median elapsed process time fell
slightly. In sequence, the six new processes had individual
p95s of 21.34, 15.10, 11.52, 11.40, 11.40 and 11.40 ms.
All six contribute to the pooled value. On C with one
reader, the median and p95 rose by 0.06 and 0.09 ms.

### Change process order on A and C

Start with the candidate in eight additional pairs per row.
Keep the same 90 matrices. All 933,120 cells matched.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.213 → 0.212 | 0.215 → 0.213 | 69.5 → 67.9 | 23.7 → 23.9 | 1.05 → 0.61 | 2.09 → 2.05 | 4.17 → 4.31 |
| C | 1 | 1 | 0.234 → 0.236 | 0.236 → 0.237 | 267.4 → 265.6 | 110.5 → 110.3 | 3.00 → 2.54 | 1.31 → 1.37 | 1.97 → 2.07 |
| A | 8 | 1 | 3.956 → 4.097 | 0.555 → 0.573 | 94.5 → 80.0 | 44.4 → 53.2 | 2.92 → 1.78 | 4.96 → 5.26 | 11.85 → 17.24 |
| C | 8 | 1 | 2.204 → 2.219 | 0.470 → 0.472 | 289.5 → 277.4 | 193.3 → 195.0 | 6.65 → 5.45 | 2.56 → 2.63 | 5.22 → 5.28 |

The increase on A with eight readers persisted in the pooled
p95, with individual values of 28.71 and 18.16 ms in the fourth
and fifth new processes. The previous revision also varied
across the run, from 7.58 to 13.38 ms. On C the median with
one reader increased by 0.06 ms in both run orders.

### Vary the order within each series

Run eight processes to establish a load, then vary the order
over eight groups of four more processes. For this paragraph
only, 1 means the earlier revision and 2 means the later one.
Use `12212112` to start, then `1221 2112 1122 2211 1212 2121
2112 1221`. Each process completes the same 90 matrices per
reader. All 2,332,800 cells matched. Show the final 32 and
the full 40 separately. The last column takes the p95 in each
process before taking the median.

| Graph | Readers | Processes | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | Pooled p95 ms | Median p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 32 | 0.233 → 0.227 | 0.235 → 0.229 | 69.5 → 67.9 | 25.9 → 25.5 | 1.16 → 0.70 | 2.26 → 2.19 | 5.13 → 5.54 | 4.30 → 4.22 |
| A | 1 | 40 | 0.237 → 0.234 | 0.238 → 0.236 | 69.4 → 67.9 | 26.6 → 25.7 | 1.18 → 0.71 | 2.29 → 2.20 | 5.06 → 5.43 | 4.30 → 4.47 |
| C | 1 | 32 | 0.234 → 0.235 | 0.236 → 0.237 | 267.4 → 265.7 | 109.9 → 109.6 | 2.97 → 2.46 | 1.31 → 1.37 | 1.92 → 1.99 | 1.91 → 1.98 |
| C | 1 | 40 | 0.234 → 0.235 | 0.236 → 0.237 | 267.4 → 265.6 | 109.5 → 109.6 | 2.95 → 2.48 | 1.31 → 1.37 | 1.92 → 1.99 | 1.91 → 1.98 |
| A | 8 | 32 | 4.295 → 4.208 | 0.617 → 0.600 | 94.5 → 80.4 | 64.0 → 63.0 | 3.48 → 2.02 | 5.67 → 5.54 | 12.06 → 11.84 | 11.72 → 11.66 |
| A | 8 | 40 | 4.299 → 4.199 | 0.617 → 0.598 | 94.5 → 80.4 | 63.9 → 62.3 | 3.48 → 2.00 | 5.69 → 5.50 | 12.23 → 11.84 | 11.72 → 11.56 |
| C | 8 | 32 | 2.233 → 2.247 | 0.483 → 0.485 | 289.5 → 277.7 | 198.9 → 200.2 | 6.64 → 5.59 | 2.56 → 2.63 | 5.27 → 5.38 | 5.19 → 5.29 |
| C | 8 | 40 | 2.233 → 2.247 | 0.483 → 0.485 | 289.5 → 277.6 | 198.9 → 199.8 | 6.64 → 5.64 | 2.56 → 2.63 | 5.25 → 5.37 | 5.20 → 5.27 |

A's increase with eight readers did not hold across different
process orders. The additional 0.06 ms per matrix on C with
one reader persisted. The peak memory reductions were present
with both reader counts. These runs are on a single machine.
Recheck the latency distribution on the deployment hardware
with the intended batch length.

## Compare temporary allocations

Count successful allocation and reallocation requests in a
separate build with a counting system allocator. Start after
loading the graph, inputs and shared fare policy. Count the
entire new size on reallocation. Live bytes subtract the old
allocation. Include readers and retained results. Use the
nine-matrix panel, one worker per reader and the median of
three fresh processes. These drivers occupied 1,864,296 and
1,863,016 bytes. Exclude the instrumented build from timing
and RSS comparisons.

| Graph | Readers | Peak extra live MiB | Requests | Total requested MiB |
| --- | ---: | ---: | ---: | ---: |
| A | 1 | 2.69 → 1.21 | 34,182 → 28,226 | 18.19 → 13.24 |
| B | 1 | 8.84 → 5.58 | 84,252 → 64,860 | 70.41 → 60.17 |
| C | 1 | 2.68 → 1.40 | 30,863 → 22,656 | 21.77 → 17.64 |
| A | 8 | 21.32 → 9.38 | 273,385 → 225,759 | 145.52 → 105.89 |
| B | 8 | 70.73 → 44.63 | 673,197 → 518,483 | 561.04 → 480.34 |
| C | 8 | 20.30 → 10.98 | 246,235 → 180,580 | 172.59 → 139.58 |

With one reader the first prepared batch used 2.02 → 0.55 MiB
above the loaded state on A, 6.29 → 3.04 MiB on B and
1.88 → 0.62 MiB on C. The next matrix added 0.23 → 0.22 MiB
on A, 1.27 → 1.27 MiB on B and 0.54 → 0.54 MiB on C at peak.
The memory saving is concentrated in preparation.

### Separate preparation and unpriced controls

Prepare each of the three priced batches without running a
matrix. Time each one as above.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.027 → 0.026 | 0.029 → 0.027 | 68.8 → 67.2 | 21.0 → 20.9 | 1.01 → 0.56 |
| B | 1 | 1 | 0.092 → 0.088 | 0.094 → 0.090 | 249.4 → 245.4 | 70.8 → 70.8 | 4.18 → 2.90 |
| C | 1 | 1 | 0.106 → 0.104 | 0.108 → 0.105 | 266.8 → 265.2 | 89.8 → 89.5 | 2.65 → 2.05 |
| A | 1 | 4 | 0.026 → 0.025 | 0.028 → 0.026 | 68.8 → 67.2 | 20.2 → 20.3 | 0.92 → 0.49 |
| B | 1 | 4 | 0.092 → 0.088 | 0.094 → 0.090 | 249.3 → 245.1 | 70.3 → 70.2 | 4.14 → 2.90 |
| C | 1 | 4 | 0.105 → 0.104 | 0.107 → 0.105 | 266.7 → 265.3 | 89.1 → 89.6 | 2.62 → 2.01 |

Run the short panel with the fare policy disabled. This control
uses a different timetable. Report the same process, setup and
matrix measurements. Changes to the scheduled fare search do
not account directly for these differences.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.036 → 0.036 | 0.038 → 0.038 | 67.3 → 67.2 | 24.7 → 24.7 | 0.22 → 0.22 | 0.56 → 0.57 | 1.33 → 1.35 |
| B | 1 | 1 | 0.220 → 0.232 | 0.222 → 0.234 | 248.7 → 248.9 | 81.6 → 85.1 | 3.61 → 4.09 | 12.90 → 13.62 | 20.68 → 19.22 |
| C | 1 | 1 | 0.126 → 0.123 | 0.127 → 0.125 | 265.0 → 265.2 | 106.6 → 104.1 | 1.70 → 1.71 | 0.44 → 0.44 | 0.93 → 0.87 |
| A | 1 | 4 | 0.037 → 0.038 | 0.034 → 0.034 | 68.2 → 68.1 | 24.8 → 24.8 | 0.25 → 0.25 | 0.24 → 0.24 | 0.49 → 0.51 |
| B | 1 | 4 | 0.268 → 0.269 | 0.185 → 0.184 | 255.5 → 255.6 | 101.3 → 100.4 | 4.55 → 5.03 | 6.09 → 6.03 | 8.49 → 7.75 |
| C | 1 | 4 | 0.135 → 0.132 | 0.132 → 0.129 | 265.5 → 265.6 | 112.4 → 110.5 | 1.77 → 1.82 | 0.21 → 0.20 | 0.39 → 0.38 |

On B with one worker the unpriced median rose by 0.72 ms.
The load time increased by 3.5 ms. Peak RSS differed by at
most 0.2 MiB in every unpriced row.

## Check the other routing paths

The [native matrix comparison](../measurements.md#compare-native-routers)
covered 66,764 positions under each of three execution strategies.
An additional 46,872 positions matched across changes of worker
count and chunk size. Compare both [native journey executables](../measurements.md#compare-native-journeys)
over six process pairs and three passes through 96 requests
per graph. All 5,184 candidate replies matched. Found and
neither count one pass. The first reply includes loading.
Warm p95 includes the second and third passes. The two
executables occupied 9,977,008 and 9,977,328 bytes.

| Graph | Found | Neither | CPU s | Peak MiB | Wall s | First ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 86 | 10 | 0.431 → 0.420 | 75.4 → 75.3 | 0.453 → 0.441 | 35.0 → 35.5 | 1.81 → 1.65 |
| B | 92 | 4 | 1.823 → 1.846 | 256.3 → 256.2 | 1.887 → 1.909 | 109.7 → 113.8 | 8.98 → 8.76 |
| C | 89 | 7 | 0.454 → 0.438 | 270.7 → 270.6 | 0.478 → 0.462 | 122.3 → 121.8 | 1.84 → 1.78 |

With the same command line executables, exercise three wide
matrices per graph, each with a four-by-four grid of pairs,
three percentiles, a 120-minute walking budget at 12 km/h
and one worker. Check two passes in each of six process
pairs. All replies matched. Load measures the first inventory
response. The first matrix excludes that response. Each
second-pass p95 covers only 18 calls per version and therefore
picks the slowest call.

| Graph | CPU s | Peak MiB | Wall s | Load ms | First matrix ms | Second-pass p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.432 → 0.431 | 72.2 → 72.3 | 0.434 → 0.433 | 28.0 → 28.0 | 72.9 → 71.1 | 69.3 → 81.4 |
| B | 0.838 → 0.839 | 255.1 → 255.1 | 0.841 → 0.842 | 84.2 → 84.5 | 129.8 → 130.7 | 137.3 → 127.4 |
| C | 1.065 → 1.050 | 272.7 → 272.6 | 1.067 → 1.051 | 108.6 → 106.9 | 475.9 → 470.9 | 101.0 → 94.5 |

Repeat A with the newer executable first, ten process pairs
and four passes. All 240 calls across both builds matched.
Warm p95 now includes 90 calls per revision. The earlier
increase did not repeat.

| Graph | CPU s | Peak MiB | Wall s | Load ms | First matrix ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.782 → 0.784 | 72.3 → 72.1 | 0.785 → 0.787 | 27.0 → 26.7 | 68.5 → 68.1 | 80.2 → 67.5 |
