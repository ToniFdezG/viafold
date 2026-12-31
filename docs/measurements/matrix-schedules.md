# When a later vehicle arrives first

An express can leave after a local and reach the terminus first.
Keeping only the earliest departure at the boarding stop can lose
that express. In the [R5 scheduled scan](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/profile/FastRaptorWorker.java#L523-L619),
the general search chooses the earliest feasible departure and keeps
a single trip on board. Viafold's [previous scan](https://github.com/ToniFdezG/viafold/blob/dda76ed764b28519c0c63373868b75ba214ab82f/crates/kernel/src/transit/raptor/scheduled.rs)
used the same decision. Here we keep one candidate per
[ordered group](../../ARCHITECTURE.md) and compare arrival times
at each stop. The measurements compare two Viafold implementations.
They cover unpriced, sampled matrices. Fare limits, through services
and transfer restrictions need their own controls.

## Repeat the synthetic checks

The [small timetable](../accuracy.md#a-later-vehicle-arrives-first)
has two trips with the same stops and permissions. From 07:55 the
first trip wins at X and the second wins at B. Before the change the
[public test](../../tests/reference/schedules.rs) failed with
`[15, 35]` instead of `[15, 25]`. It checks every eligible ride and
each cutoff independently, including arrivals after a delay.
The [kernel tests](../../crates/kernel/src/transit/raptor/scheduled/tests.rs)
also exercise out-of-order input, ties and the fallback that scans
each vehicle separately.

```sh
. ./scripts/env.sh
cargo test --locked --test reference schedules::
cargo test --locked -p viafold-kernel transit::raptor::
cargo build --locked --release --no-default-features --bin viafold
uv run --no-project --python 3.13 python -IB scripts/check_schedules.py \
    target/release/viafold target/release/viafold
```

For the larger [control](../../scripts/check_schedules.py), alternate
long and short dwells at 30 intermediate stops. Long dwells let the next
trip depart one second earlier. Move the even and odd trips to separate
routes for the control. That removes all within-pattern crossings while
preserving every arrival, departure, stop and boarding rule. Neither
prices nor filters depend on route identity in this experiment. Keep
the original route IDs in actual data.

Use a trusted CLI built at `dda76ed` as the first argument to measure
the previous behavior. Both binaries read the same graph built by the
first CLI. Its result on the two ordered routes must match the second
CLI on the single route, including missing cells and end records.
With `--pairs 32` also time alternating runs of the single-route case.
Each process handles one warm-up pass followed by four timed passes of
the [24 matrix requests](../../scripts/performance/workloads.py). The
timer includes the local pipe round trip. CPU and peak RSS cover the
entire child process.

Of 2,112 cells, 493 changed with 1,440 trips and 184 with 4,096
trips. All 24 requests at each size had at least one changed
answer. Reachability stayed at 1,302. Both candidate results matched
the ordered controls. The previous binary failed the same check.

## Check the affected trips

For each eligible pickup in a crossing pattern, sort active runs by
departure at that call. Inspect adjacent runs and select the downstream
drop-off with the greatest improvement in arrival, preferring the last
on ties. Deduplicate by pattern, pickup, drop-off and earlier departure.
Require two linked stops and a departure `d` in 65–79,200 service
seconds. Rotate across patterns, shuffling within each with seed 1729.
Keep at most 457 cases per network. These are the
[three matrix networks](concurrent-routing.md#workload). Use projected
service on 15 July 2027 for A and B, and 19 January 2027 on C. The
graphs occupy 50.0, 168.3 and 216.1 MiB respectively. The input snapshots
and point coordinates are private.

| Network | Active scheduled patterns | With crossings | Active scheduled trips | Selected pairs |
| --- | ---: | ---: | ---: | ---: |
| A | 330 | 3 | 17,828 | 70 |
| B | 1,974 | 199 | 45,060 | 457 |
| C | 761 | 3 | 16,681 | 82 |

Start at the stop coordinates at `d − 63`, `d − 62` and `d − 61`
seconds. Street connectors can move the actual last boarding second.
Allow one ride, 120 minutes, walking at 3.6 km/h, one draw at the
requested time and seed 1729. Compare each cell with the elapsed
seconds from `journey_matrix` rounded down to minutes. Allow and count
estimates in the latter. Repeat with two walk budgets.

| Walk per leg | Cells | Estimated detailed trips | Different minutes or status before → after | Changed cutoff counts / checks |
| --- | ---: | ---: | ---: | ---: |
| 1 min | 1,827 | 336 | 166 → 7 | 271 / 7,257 |
| 5 min | 1,827 | 390 | 172 → 13 | 268 / 7,395 |

At each budget 159 cells shortened, all to the detailed minute.
No cell gained or lost a trip. Detailed replies were unchanged. Check
one opportunity at the destination at 28 and 120 minutes and at each
old and new minute and its successor within 1–120. Include all distinct
thresholds for all three departures. All counts followed the strict
cutoff rule. This deliberately selected panel cannot estimate a
network-wide error rate.

With a one-minute walk, the seven remaining differences had the
same vehicle arrival. The final walking time differed by one second
in each case, crossing a minute boundary. With five minutes, ten
disagreements had the same vehicle arrival and a 1–7 second difference
in the final walk. For the other three, changing the sampling seed
changed the matrix time. Compare street connectors and frequency
sampling separately. The [earlier experiment](../../CHANGELOG.md#plan-two-matrix-fixes-after-010)
did not retain its queries. Its seven differences cannot be identified
with these seven.

## Measure the cost

On 31 December 2026 we ran [the native driver](../measurements.md#compare-native-routers)
on macOS 26.6 arm64, Apple M5 with ten logical CPUs and 24 GiB,
Rust 1.97.1 and Python 3.13.16.
Compare the source in this change with `dda76ed`. The earlier baseline
build at `057a925` has identical Rust sources, manifests and lockfile.
Use locked release builds without default features. Read the same
saved graph for each side, alternate launch order and rotate the
three networks. One thread, 16 origins by 16 destinations, 33 clocks,
20 minutes per walk at 4.5 km/h, three rides, a two-hour limit,
one-minute windows and seed 1729. B has 38,650 active inexact frequency
periods. None of these panels contains exact periods.

Each cell below shows the median across 12 launches per side, before
and after. Compute p50 and nearest-rank p95 from the last 32 calls of
each process. Single calls create a query per clock. Batch calls keep
the selection and street access across clocks. CPU, wall time and peak
RSS include loading and the first call. Disk use is unchanged. For
each mode the ordered digests matched across all 25,344 cells, including
825 unreachable values. Reusing the same inputs does not constitute a
second independent sample.

| Network and calls | Load ms | First ms | Warm p50 ms | Warm p95 ms | CPU ms | Wall ms | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A, single | 21.44 → 21.26 | 21.25 → 20.91 | 10.198 → 9.729 | 10.543 → 10.027 | 372.54 → 356.26 | 374.44 → 358.14 | 68.73 → 68.27 |
| B, single | 72.64 → 72.44 | 78.93 → 75.55 | 69.608 → 67.168 | 70.563 → 68.448 | 2365.03 → 2287.92 | 2370.74 → 2291.56 | 252.75 → 249.83 |
| C, single | 95.20 → 94.30 | 312.37 → 311.10 | 9.558 → 8.842 | 22.882 → 22.128 | 759.46 → 735.13 | 761.34 → 737.00 | 266.86 → 266.41 |
| A, batch | 21.40 → 21.29 | 21.25 → 20.96 | 3.406 → 2.999 | 3.638 → 3.159 | 154.38 → 141.15 | 156.12 → 142.88 | 68.68 → 68.20 |
| B, batch | 72.79 → 72.81 | 78.82 → 75.49 | 62.754 → 60.355 | 63.685 → 61.633 | 2144.10 → 2067.75 | 2147.80 → 2070.84 | 252.70 → 249.69 |
| C, batch | 94.81 → 94.71 | 310.79 → 311.29 | 4.826 → 4.199 | 17.905 → 17.379 | 604.43 → 584.22 | 606.16 → 585.91 | 266.81 → 266.35 |

The warm p95 fell in 68 of the 72 pairs. The median paired reduction
per row was 2.82–13.05%. CPU fell by 2.97–8.63% and peak RSS by
0.17–1.21%.
These are paired ratios, so they can differ from the ratios of the
displayed medians. Startup was less consistent. For C in batch mode
the median paired first call took 0.31% longer. On B the median paired
load time for single calls rose 0.28%. Neither increase repeated
in 32 further pairs. The first call on C rose in 15 pairs (median
change −0.21%). For B we retained only the first two clocks to
isolate startup. Load time rose in 13 pairs (median −0.17%).

### End to end through the CLI

Send the first 32 clocks to the CLI one at a time over pipes. Run
one warm-up pass followed by one timed pass. Check all 24,576 cells
and terminal records in each pass. The replies matched byte for byte.
Latency includes the pipe round trip. CPU and RSS cover the whole
process. Each entry is the median across eight launches per side.

| Network | Warm p50 ms | Warm p95 ms | CPU ms | Peak MiB |
| --- | ---: | ---: | ---: | ---: |
| A | 10.25 → 9.89 | 10.73 → 10.44 | 696.76 → 672.34 | 70.85 → 70.13 |
| B | 70.76 → 67.94 | 72.49 → 69.77 | 4605.87 → 4423.98 | 255.05 → 252.19 |
| C | 9.68 → 8.89 | 10.32 → 9.77 | 1076.85 → 1022.77 | 268.97 → 268.56 |

## Separate the cost of the new scan

Take the previous search and apply two changes on their own. Reuse
one set of pattern marks across the rounds of each origin and skip
random number generator setup on layers without frequencies. Use
this as the control for the new selection, ordering and boarding
code. Keep the same trip clocks and all other policies. The table
shows the median percentage change **within pairs** across eight
alternating pairs per row. Negative values mean lower costs.
The same 25,344 cells matched per mode.

| Network and calls | Warm p50 | Warm p95 | CPU | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| A, single | −2.27% | −0.01% | −1.95% | −0.82% |
| B, single | −3.81% | −3.24% | −3.48% | −1.16% |
| C, single | −5.71% | −2.41% | −2.22% | −0.20% |
| A, batch | −9.69% | −10.50% | −6.81% | −0.85% |
| B, batch | −4.36% | −4.15% | −4.05% | −1.19% |
| C, batch | −10.82% | −3.08% | −2.71% | −0.22% |

A's single-call p95 rose in four pairs and fell in four. In a separate
32-pair repetition it fell in 25 pairs, by 3.44% at the median.
Large crossing groups with incompatible
arrival orders can require a scan per vehicle. The controls measure
specific workloads and do not bound that worst case.

### Dense timetables

Repeat the two dense controls with 32 alternating pairs. The compact
graphs have 474,760 and 1,314,056 bytes respectively. For native calls,
take every other point from the same 21-point diagonal for both axes.
Use one thread, the first 129 departures at intervals of 109 seconds
from 07:30 on 15 July 2026, five-minute windows, three rides, a
60-minute trip limit and five minutes on foot at 3.6 km/h per leg.
Use the last 128 requests for warm statistics. Each candidate digest
matched the corresponding two-route control, with 9,804 reachable
cells out of 15,609. The CLI rows use the [24-request workload](#repeat-the-synthetic-checks)
above, so compare changes only within each row.

| Trips | Workload | Comparison base | Warm p50 | Warm p95 | CPU | Peak RSS |
| ---: | --- | --- | ---: | ---: | ---: | ---: |
| 1,440 | Single | Reused marks and no seed | −9.24% | −9.88% | −11.37% | −11.58% |
| 4,096 | Single | Reused marks and no seed | −17.85% | −17.32% | −20.26% | −16.18% |
| 1,440 | Batch | Reused marks and no seed | −14.33% | −15.30% | −13.87% | −10.90% |
| 4,096 | Batch | Reused marks and no seed | −26.34% | −24.58% | −26.36% | −15.75% |
| 1,440 | CLI | Reused marks and no seed | −9.23% | −10.69% | −9.75% | −9.16% |
| 4,096 | CLI | Reused marks and no seed | −13.99% | −17.68% | −18.56% | −13.32% |
| 1,440 | CLI | `dda76ed` | −43.43% | −43.05% | −38.93% | −8.35% |
| 4,096 | CLI | `dda76ed` | −44.49% | −44.49% | −41.56% | −13.18% |

An earlier prototype separated all crossing departures, even when
arrivals stayed ordered. At 1,440 trips the native batch p95 rose
5.2% over 40 pairs with both independent improvements in the control.
We rejected that version. Here each dwell reverses adjacent departures
but both interleaved sequences remain ordered. A single scan suffices.
Other crossings still require multiple scans. The panel isolates
timetable behavior and should not be used to predict city-wide gains.
