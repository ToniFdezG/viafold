# Preparing a shared fare policy

A few prices on a network with many named fare types leave
most possible pairs undefined. Measure the cost of resolving
rules separately from the time spent searching the network.
A [sparse index](../../crates/kernel/src/fares/discounts.rs)
keeps offsets for every type and only the stated pairs. A
complete tariff still uses a flat array. The [price conversion](../../crates/kernel/src/fares/numbers.rs)
keeps the original decimal rounding.

## Repeat the synthetic comparison

The [reader example](../../examples/measure_fares.rs) loads the
bundled street grid and two copies of the same GTFS schedule
with different feed names. From the repository root, run

```sh
cargo build --locked --no-default-features --release --example measure_fares
target/release/examples/measure_fares 1024 varied 8 6
target/release/examples/measure_fares 512 all 8 3
```

The four arguments select the number of types, directed
discounts, readers and rounds per reader. The first output
line gives input, network and policy construction time in
nanoseconds. Each subsequent line gives the nanoseconds
for validation, one matrix and one journey search, grouped
by reader in round order. Each search does its own preparation.
Time the whole process separately for CPU, wall time and peak
resident memory. A failed result check exits with an error.

| Layout | Rule from type i | Maximum types |
| --- | --- | ---: |
| `one` | Only the first type has a rule, to the next | 1,024 |
| `cycle` | Next type, wrapping back to zero | 1,024 |
| `varied` | Same cycle with varying type and transfer prices | 1,024 |
| `all` | Every type including itself | 512 |

All readers share the network and policy, use one worker
each and start after the last thread is created. They run
independently after this point. Use 15 July 2026 at 07:55,
a one-minute window, one draw, seed 1729, two rides, up to
five minutes of walking and one hour in total. Vary the cap
from 2.50 to 2.49 and then 5.00. Repeat the same origin
eight times. At 2.49 all 16 matrix entries must be missing
and there must be no journey. At the other two caps each
row must give 14 and 34 minutes and the journey to the
second destination must cost 2.50. The [priced matrix](../advanced.md#compare-time-and-fare)
samples a departure **within** the minute. The [unpriced
example](../first-journey.md#compare-a-departure-with-a-deadline)
starts at the minute boundary and gives 15 and 35 minutes.

Only the first two types are used by the transfer on this
fixture. The additional rows stress policy preparation.
For different prices on the same local route identifiers,
see the [cross-feed tests](../../tests/native/fare_feeds.rs).
They also check both sides of the cap after saving and
reloading the graph and policy.

## Vary the rule count

On 30 December 2026 compare `4212047` with `18dd04e` on
the [same host](concurrent-routing.md#workload). Both
versions accept repeated identifiers across feeds.
Build each kernel in a separate target directory. Link
the same example from this revision to each release library.
Compilation is outside
the timed runs. The following recipe takes two local checkouts.
Run it from the checkout containing the example.

```sh
compare_fare_kernel() (
    set -eu
    checkout=$1
    output=$2
    cargo build --locked --release --manifest-path "$checkout/Cargo.toml" \
        --target-dir "$output" -p viafold-kernel
    rustc --edition 2024 -O -C lto=thin \
        --extern "viafold_kernel=$output/release/libviafold_kernel.rlib" \
        -L "dependency=$output/release/deps" examples/measure_fares.rs \
        -o "$output/measure_fares"
)

# Set EARLIER and LATER to checkout paths for the two revisions.
work=$(mktemp -d)
compare_fare_kernel "$EARLIER" "$work/earlier"
compare_fare_kernel "$LATER" "$work/later"
"$work/earlier/measure_fares" 1024 cycle 8 6
"$work/later/measure_fares" 1024 cycle 8 6
```

Use one or eight readers. Alternate six pairs of fresh processes
for each row below, except four pairs for the two largest full
tables. Take the median of process values. For timings within
each process take its median first. The nearest-rank matrix
p95 pools all calls, including the first. CPU includes user and
system time. A process includes input construction, all three
operations, checks and output.

The executables occupied 3,270,552 and 3,334,760 bytes.
Across the two versions all 235,008 matrix entries and
14,688 journey checks matched the expected results.

### Eight readers

| Types | Rules | Rounds | CPU s | Wall s | Peak MiB | Validate ms | Matrix ms | Matrix p95 ms | Journey ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | all | 60 | 0.0919 → 0.0889 | 0.0154 → 0.0152 | 4.65 → 4.63 | 0.0034 → 0.0023 | 0.1557 → 0.1536 | 0.1870 → 0.1875 | 0.0211 → 0.0191 |
| 16 | all | 30 | 0.1198 → 0.0710 | 0.0215 → 0.0136 | 4.94 → 4.81 | 0.0862 → 0.0311 | 0.2643 → 0.1946 | 0.3315 → 0.2722 | 0.1104 → 0.0463 |
| 128 | one | 18 | 0.0992 → 0.0400 | 0.0167 → 0.0092 | 7.20 → 4.73 | 0.0945 → 0.0086 | 0.3650 → 0.2025 | 0.4745 → 0.2415 | 0.1505 → 0.0334 |
| 256 | cycle | 12 | 0.2055 → 0.0383 | 0.0311 → 0.0090 | 14.44 → 4.85 | 0.3610 → 0.0450 | 0.9603 → 0.2374 | 1.3253 → 0.2988 | 0.5424 → 0.0695 |
| 1,024 | cycle | 6 | 1.4396 → 0.0485 | 0.1978 → 0.0127 | 149.31 → 5.85 | 4.0289 → 0.1969 | 15.7322 → 0.4116 | 27.2767 → 0.5592 | 7.4493 → 0.2396 |
| 1,024 | varied | 6 | 1.4865 → 0.0519 | 0.2187 → 0.0150 | 150.45 → 6.13 | 3.6303 → 0.2023 | 18.1202 → 0.4201 | 27.9330 → 0.5720 | 8.1595 → 0.2549 |
| 256 | all | 3 | 1.6037 → 0.4492 | 0.2321 → 0.0762 | 20.69 → 12.88 | 21.3092 → 6.2027 | 21.4198 → 6.1950 | 31.2310 → 7.5102 | 20.4393 → 5.7512 |
| 512 | all | 3 | 7.2252 → 2.1822 | 1.0362 → 0.3595 | 61.63 → 43.84 | 95.2778 → 28.3646 | 103.3689 → 29.1296 | 136.1448 → 35.8143 | 95.8215 → 31.0152 |

### One reader

| Types | Rules | Rounds | CPU s | Wall s | Peak MiB | Validate ms | Matrix ms | Matrix p95 ms | Journey ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | all | 60 | 0.0099 → 0.0099 | 0.0108 → 0.0108 | 4.04 → 4.03 | 0.0012 → 0.0008 | 0.1175 → 0.1169 | 0.1228 → 0.1210 | 0.0079 → 0.0075 |
| 16 | all | 30 | 0.0120 → 0.0095 | 0.0131 → 0.0107 | 4.17 → 4.12 | 0.0439 → 0.0171 | 0.2013 → 0.1706 | 0.2100 → 0.1778 | 0.0538 → 0.0273 |
| 128 | one | 18 | 0.0117 → 0.0068 | 0.0127 → 0.0078 | 4.45 → 4.09 | 0.0528 → 0.0056 | 0.3268 → 0.1787 | 0.3405 → 0.1950 | 0.0976 → 0.0178 |
| 256 | cycle | 12 | 0.0177 → 0.0058 | 0.0187 → 0.0067 | 5.26 → 4.18 | 0.1773 → 0.0265 | 0.7244 → 0.1806 | 0.8235 → 0.2150 | 0.3249 → 0.0400 |
| 1,024 | cycle | 6 | 0.0695 → 0.0065 | 0.0708 → 0.0077 | 20.65 → 4.45 | 1.2461 → 0.1075 | 6.6935 → 0.2694 | 8.6482 → 0.3340 | 3.0365 → 0.1306 |
| 1,024 | varied | 6 | 0.0942 → 0.0081 | 0.0962 → 0.0095 | 20.58 → 4.43 | 1.6399 → 0.1411 | 8.8474 → 0.3455 | 13.0650 → 0.5865 | 3.8876 → 0.1584 |
| 256 | all | 3 | 0.1052 → 0.0574 | 0.1065 → 0.0586 | 12.44 → 11.29 | 9.6590 → 4.2049 | 10.6170 → 4.3780 | 14.7530 → 5.8594 | 9.2649 → 4.4932 |
| 512 | all | 3 | 0.2703 → 0.1468 | 0.2720 → 0.1481 | 31.98 → 27.87 | 24.3449 → 12.0862 | 26.9889 → 11.4469 | 44.2025 → 15.4345 | 25.0254 → 12.0800 |

The 1,024-type cycle eliminated the largest table of unused
pairs. With eight readers, peak RSS fell from 149.31 to
5.85 MiB. Varying the prices gave a similar reduction. At
512 types with all 262,144 rules present the input itself
takes space, and the peak fell from 61.63 to 43.84 MiB.
For the single-type case memory and time stayed close. The
eight-reader p95 rose by about half a microsecond.

### Check the allocations separately

In a separate [allocator run](fare-rounds.md#separate-allocation-requests-from-peak-memory),
use the 1,024-type cycle with three rounds per reader.
Synchronize the readers at the start of **each** round.
The instrumented drivers occupied 3,379,480 and 3,444,280
bytes. After constructing the shared policy, take the
median of three processes per version and setting.

| Readers | Peak extra live bytes | Allocation requests | Cumulative bytes requested |
| ---: | ---: | ---: | ---: |
| 1 | 16,888,170 → 86,416 | 74,966 → 1,111 | 153,765,896 → 1,259,832 |
| 8 | 135,080,014 → 587,104 | 598,636 → 7,959 | 1,230,053,374 → 10,018,150 |

An allocator can reuse a block many times during a process.
Cumulative bytes therefore cannot be used to size a memory
budget. Even the live count excludes stacks and allocator
overhead. Use peak RSS on the intended inputs and host.

## Check a single price on larger networks

Repeat [the batch panel](fare-rounds.md#repeat-the-same-batches)
against `9926523`, before support for feed-specific prices,
and `18dd04e`. Both versions accept the policy used here.
Drivers occupied 1,729,720 and 1,797,432 bytes. Each batch
uses a single type, no discounted transfers and a cap of
2.49, 2.50 or 5.00. Alternate six pairs of processes per
setting. Include the first request in the matrix p95.
All 116,640 priced and 23,328 unpriced entries matched,
including missing results. The priced set also matched
independent calls. This panel has much less work in price
resolution than the large synthetic policies.

| Graph | Readers | Workers each | CPU s | Wall s | Peak MiB | Load ms | Setup ms | Matrix ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1 | 0.054 → 0.054 | 0.055 → 0.056 | 69.3 → 69.3 | 25.2 → 24.9 | 1.07 → 1.17 | 2.29 → 2.32 | 4.68 → 4.79 |
| B | 1 | 1 | 0.310 → 0.315 | 0.313 → 0.318 | 251.9 → 251.9 | 85.5 → 85.4 | 4.39 → 5.27 | 18.17 → 18.45 | 48.38 → 48.69 |
| C | 1 | 1 | 0.134 → 0.131 | 0.135 → 0.133 | 267.4 → 267.5 | 105.0 → 102.3 | 2.82 → 2.99 | 1.35 → 1.32 | 2.13 → 2.09 |
| A | 1 | 4 | 0.062 → 0.062 | 0.046 → 0.045 | 71.0 → 70.8 | 27.9 → 26.8 | 1.20 → 1.25 | 0.88 → 0.90 | 2.40 → 2.51 |
| B | 1 | 4 | 0.420 → 0.406 | 0.240 → 0.236 | 259.7 → 259.6 | 112.9 → 111.7 | 6.18 → 7.18 | 7.94 → 7.43 | 22.96 → 20.72 |
| C | 1 | 4 | 0.140 → 0.137 | 0.132 → 0.129 | 268.2 → 268.1 | 107.0 → 105.1 | 2.96 → 3.11 | 0.49 → 0.47 | 0.84 → 0.80 |
| A | 8 | 1 | 0.573 → 0.615 | 0.131 → 0.145 | 93.4 → 92.9 | 55.1 → 63.2 | 3.15 → 3.76 | 5.93 → 6.10 | 12.11 → 12.52 |
| B | 8 | 1 | 4.479 → 4.391 | 0.758 → 0.735 | 313.4 → 313.4 | 185.3 → 176.3 | 12.84 → 13.57 | 42.02 → 41.47 | 124.39 → 121.84 |
| C | 8 | 1 | 0.432 → 0.431 | 0.191 → 0.189 | 289.0 → 288.8 | 140.0 → 137.3 | 5.58 → 6.10 | 2.10 → 2.15 | 4.40 → 4.40 |

At eight readers the median CPU time rose by 42 ms on A.
The p95 rose by 0.41 ms on A, fell by 2.55 ms on B and
was unchanged to two decimals on C. There is no consistent
improvement in total time for a single type.

### Separate validation from schedule construction

In the end-to-end runs above, setup took longer on every
network. To locate the cost, time each stage in a separate
instrumented build. Construct 30 batches per process with
one worker, alternating the three caps. Run each version four times
per graph, reversing the sequence each time. The sequence
also included a separate lookup experiment. The table gives medians in microseconds over the
last 29 batches per process. Include validation, pattern
resolution and discount preparation under price rules.
Schedules include trip selection and stop-major clock tables.
The total includes other work such as linking destinations.

| Graph | Price rules µs | Schedules µs | Total setup µs |
| --- | ---: | ---: | ---: |
| A | 19.9 → 15.7 | 680 → 681 | 803 → 807 |
| B | 146.4 → 115.6 | 3,717 → 3,775 | 4,410 → 4,514 |
| C | 70.9 → 53.3 | 2,411 → 2,401 | 2,687 → 2,666 |

The earlier instrumented sources were `a1ba752`, the merge
of `9926523` and its measurement notes. The probes add overhead. Price rules
took less time on all three graphs. The larger differences
in total setup varied with the run. Check the cost of
preparing [scheduled service](../../crates/kernel/src/transit/mcraptor/timetable.rs)
and reading its clocks under repeated searches before drawing
conclusions about short queries.

### Check the other routing paths

Repeat [the native route comparison](../measurements.md#compare-native-journeys)
with the uninstrumented CLI, six pairs of processes and three
passes over 96 requests per graph. The executables occupied
9,944,784 and 9,977,008 bytes. All 5,184 candidate replies
matched. Found and neither are counts per pass. The first
reply includes loading and the warm p95 pools passes two
and three.

| Graph | Found | Neither | CPU s | Peak MiB | Wall s | First ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 86 | 10 | 0.410 → 0.400 | 75.5 → 75.4 | 0.431 → 0.422 | 35.7 → 33.9 | 1.73 → 1.67 |
| B | 92 | 4 | 1.814 → 1.825 | 256.2 → 256.3 | 1.879 → 1.888 | 111.8 → 112.9 | 8.42 → 10.01 |
| C | 89 | 7 | 0.444 → 0.431 | 270.6 → 270.5 | 0.469 → 0.454 | 119.2 → 116.7 | 1.79 → 1.78 |

On B reverse the order for eight more pairs. All 2,304
additional replies matched. With results still shown in
revision order the p95 changed from 8.51 to 8.73 ms and
CPU from 1.804 to 1.810 s. The direction persisted but
the size of the difference did not. Recheck on another
host before assigning a latency budget.
