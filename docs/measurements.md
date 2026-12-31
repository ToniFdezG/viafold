# Measuring cost and accuracy together

Use a release build. Run one child per network and keep it open for
several passes. The [measurement tool](../scripts/measure.py) requires a
POSIX host running macOS or Linux and Python 3.13. On Linux, install
GNU time at `/usr/bin/time`. Run from a fresh checkout with uv. Use a separate
Cargo target directory for each checkout, including temporary
copies of the same version. A shared target can reuse test binaries
from a different revision. Check the regression test names as well
as the overall count before comparing binaries.

The [process monitor](../scripts/measure_process.py) measures one native
command through shutdown. On Linux the command runs under GNU time to
[exclude the Python caller from its peak RSS](performance.md#measure-peak-memory).
CPU, elapsed time and fault counts include the small monitor there.
Treat Linux RSS measured with earlier scripts as unreliable and repeat
both sides with one revision of the driver. On macOS we use the child's
resource usage directly. The installed upload client reports its own
peak separately.

```sh
. ./scripts/env.sh
cargo build --release --locked
D=$(mktemp -d)
mkdir "$D/transfer"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/transfer/"
target/release/viafold build "$D/transfer" "$D/transfer.viafold"
uv run --no-project --python 3.13 scripts/measure.py "$D/transfer.viafold" examples/transfer.ndjson
```

## Compare graph builds

Use [the build comparison](../scripts/compare_builds.py) for changes that
preserve the graph format and contents. Save a release executable from
the previous revision outside the checkout. After building the candidate
with the same compiler, build flags and features, run

```sh
uv run --no-project --python 3.13 python -IB scripts/compare_builds.py \
  "$D/transfer" --baseline "$D/before/viafold" --candidate target/release/viafold
```

Replace `"$D/before/viafold"` with the saved executable. Use the same
input directory for both versions. Each build runs in a fresh process
and writes a new temporary graph. Four pairs alternate order by default.
Choose a different count with `--repeats` and the same access profile
for both versions with `--profile`. A failed build, missing file or
different SHA-256 digest aborts the comparison.

CPU includes user and system time. Wall time includes startup, input,
compilation, graph serialization and shutdown. Hashing and cleanup run
outside the measurement. Linux CPU and elapsed times include the small
monitor. Peak RSS is for the command it measures. The report includes
each sample and medians without printing file paths
or hashes. Host activity and filesystem caches can affect the results.
The tiny fixture checks correctness. Use a representative network for
resource planning.

### Verify the import cache

Run the same [build comparison](../scripts/compare_builds.py) with
`--reuse` on two versions that write the same managed format and key.
For each binary and round it starts with a new directory, creates one
managed graph, verifies a hit and changes the pedestrian boundary setting.
It restores the initial settings to force a rebuild. The intermediate
graph with different settings is excluded from the timing report.

```sh
uv run --no-project --python 3.13 python -IB scripts/compare_builds.py \
  "$D/transfer" --baseline "$D/before/viafold" --candidate target/release/viafold \
  --reuse --repeats 3
```

A successful run requires all three statuses, identical bytes for
every comparable graph and no file replacement or modification time
change on a hit. Validation of the input bytes **inside** the child
counts towards cost. A separate digest of the resulting graph runs
after the child exits. Use the plain comparison separately for graphs
created without the [import key](installation.md#reuse-a-saved-graph-after-checking-its-inputs).

#### Cost of the first implementation

On 29 December 2026 compare normal builds at `169e8c1` with the
[managed importer](../src/build_cache.rs) introduced in `d5acd4b`.
Use the CLI at `fa89729` and SHA-2 0.10.9, release mode, HTTP
enabled, Parquet disabled, Rust 1.97.1 and Python 3.13 on macOS arm64.
These are the three [pedestrian import inputs](#build-with-pedestrian-boundaries)
with respectively 80,242,980, 193,117,775 and 338,497,370 source bytes.
Use the standard access profile with a single PBF reader.

Each cell gives the median of three fresh processes as **CPU seconds /
wall seconds / peak MiB**. Rotate the first four builds. Prime the
rebuild with a copy of a managed graph with pedestrian perimeters enabled.
The last three timings use the same managed graph and alternate the
order. A hit includes a full source read. Load runs `info` on a fresh
stream. First route includes startup, load and one ordinary journey.

| Operation | A | B | C |
| --- | ---: | ---: | ---: |
| Earlier plain build | 2.877 / 2.898 / 257.7 | 6.975 / 7.039 / 716.2 | 14.521 / 14.584 / 1044.8 |
| Plain build | 2.876 / 2.896 / 257.8 | 6.962 / 6.994 / 718.0 | 14.520 / 14.565 / 1045.0 |
| Managed creation | 3.152 / 3.172 / 257.9 | 7.624 / 7.655 / 715.7 | 15.877 / 15.927 / 1045.3 |
| Managed rebuild | 3.168 / 3.185 / 276.8 | 7.701 / 7.736 / 756.3 | 16.063 / 16.139 / 1070.8 |
| Hit | 0.161 / 0.162 / 68.6 | 0.416 / 0.426 / 243.5 | 0.688 / 0.697 / 266.2 |
| Load | 0.023 / 0.025 / 68.7 | 0.081 / 0.083 / 243.6 | 0.102 / 0.104 / 266.2 |
| First route | 0.035 / 0.036 / 70.8 | 0.104 / 0.115 / 252.1 | 0.410 / 0.419 / 270.7 |

Plain files stayed byte-identical at 52,443,232, 176,481,648 and
226,560,736 bytes. Each managed file adds 96 bytes and a separate empty
lock. All 360 routes on the plain and managed graphs agreed with the
previous binary. A managed rebuild verifies and drops the old graph
before importing. Peak RSS can still rise, here by up to 38.3 MiB
over the plain build. Source verification also makes a hit more
expensive than opening a known immutable graph.

For a process interruption check on A, update a private disposable
copy and terminate only its builder, first at the 64-byte header and
then after 18,082,888 bytes of the new file. Both times the complete
52,443,328-byte target retained its digest. The next caller reused it
and a subsequent boundary change published a new graph. The original
partial file remained unused. CI also [injects a failed write](../crates/kernel/src/publication.rs)
without depending on timing.

#### Check unchanged sources

Repeat the hit check on 29 December 2026 with the same machine, inputs,
features and access profile. Compare `fa89729` with the switch to
[SHA-2 0.11.3](../Cargo.lock). Alternate order over six pairs of new
processes per graph. Reuse the exact same managed file throughout.
Check the status each time and its inode and digest before and after.
The input and output files may be in the operating system cache.

| Graph | Previous CPU s / wall s / peak MiB | Updated CPU s / wall s / peak MiB |
| --- | ---: | ---: |
| A | 0.165 / 0.167 / 68.6 | 0.053 / 0.055 / 68.5 |
| B | 0.418 / 0.420 / 243.4 | 0.150 / 0.152 / 243.2 |
| C | 0.691 / 0.693 / 266.1 | 0.222 / 0.224 / 266.0 |

These medians include source verification and graph loading. The
64–68% reduction in process CPU applies to this arm64 host. A hit
still reads every byte. Loading a known immutable graph costs less.

A separate three-round build trial with the updated dependency used
the same rotation as above. All 360 routes and every comparable graph
matched, including managed files written by the previous version.

| Operation | A | B | C |
| --- | ---: | ---: | ---: |
| Plain build | 2.923 / 2.943 / 257.8 | 7.105 / 7.133 / 714.8 | 14.788 / 14.849 / 1041.8 |
| Managed creation | 2.969 / 2.986 / 258.1 | 7.339 / 7.397 / 713.8 | 14.974 / 15.051 / 1043.3 |
| Managed rebuild | 2.992 / 3.009 / 276.0 | 7.451 / 7.509 / 780.3 | 15.090 / 15.155 / 1065.8 |
| Load | 0.024 / 0.026 / 68.6 | 0.083 / 0.084 / 243.6 | 0.107 / 0.108 / 266.0 |
| First route | 0.035 / 0.037 / 70.5 | 0.106 / 0.112 / 251.9 | 0.416 / 0.418 / 270.4 |

Rebuilds still reached up to 65.5 MiB above plain builds. Budget for
both phases of a refresh even though the old graph is dropped first.

### Read list offsets in place

A saved graph stores the boundaries of adjacent lists as
little-endian 64-bit words. The [section reader](../crates/kernel/src/saved/io.rs)
can inspect the words in its existing buffer. It checks the count,
zero start, monotone order, representable total and padding before
returning a view. Equal neighbors give an empty list. The view borrows
byte arrays, so the input can start at any address. Dropping the
section ends the borrow. No address or offset array is cached between
loads.

The [reader tests](../crates/kernel/src/saved/tests.rs) include graph
formats 7 and 8, short reads, interrupted reads and damaged tables.
A [unit test](../crates/kernel/src/saved/io.rs) also checks an empty
table when the caller expects the maximum possible list count. Adding
one to that count used to wrap and allow the empty table through to
an indexing panic. This is a reader-level test. We did not reproduce
the impossible count through a public graph load.

#### Separate allocations from resident memory

On 31 December 2026 use Rust 1.97.1, Python 3.13.16 and macOS 26.6
arm64 on an Apple M5 with ten logical CPUs and 24 GiB. Compare the
`705adbe` reader with the change above, in locked release builds
without default features. Use the same three [saved networks](measurements/matrix-schedules.md#measure-the-cost)
in each process. Disk and allocator measurements are in **bytes**.

| Graph | File size | Requested before | Requested after | Live after loading, both | Maximum live, both |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 52,443,232 | 76,511,715 | 75,033,635 | 50,444,173 | 59,500,773 |
| B | 176,487,328 | 273,340,399 | 264,301,143 | 169,437,614 | 228,681,006 |
| C | 226,560,744 | 323,782,836 | 317,845,724 | 208,182,016 | 248,576,064 |

Count allocation requests separately during `GraphFile::load` after
opening the header. Each file used 45 fewer requests. These totals
count the full requested sizes, including replacements. They measure
allocator traffic. Live bytes and maximum live bytes did not change
on these graphs. The file reader can allocate its largest buffers in
another phase.

Load each file twice per reader with this counter, compare the encoded
bytes with the source, then repeat with `Network::from_bytes` and
`Network::load`. Reject a byte limit one below the file size, a missing
final byte and a flipped last byte. All seven files passed, including
the original and expanded versions of two small timetable controls.

#### Measure the whole process

Use the uninstrumented CLI in a new process. Send one `{"op":"info"}`
record over `stream`, close the pipe and verify the full reply and exit.
Condition both binaries first. Rotate all three networks across 24
blocks and alternate the order of the builds (ABBA, BAAB). Pair the
first two and last two launches in each block. Also compare both
launches of each build. These calls include startup, loading, one
reply and shutdown. The OS may cache the file.

| Graph | Wall ms | CPU ms | Peak RSS MiB | Paired peak change | Higher peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 25.419 → 25.397 | 23.880 → 23.817 | 68.266 → 66.875 | −2.07% | 0/48 |
| B | 86.173 → 85.851 | 84.333 → 84.063 | 243.203 → 243.109 | −0.03% | 11/48 |
| C | 106.960 → 106.847 | 105.533 → 105.354 | 265.781 → 261.000 | −1.82% | 0/48 |

The first three columns are medians per build. The percentage is
the median of within-pair differences relative to the earlier build.
For C the median paired change was +0.54% for both CPU and wall time,
despite the slightly lower separate medians. Repeated launches of the
same build also differed. A drop in per-process peak on two graphs
does not by itself establish an improvement on a [managed refresh](#verify-the-import-cache).

#### Check warm calls after loading

Repeat the [native schedule workload](measurements/matrix-schedules.md#measure-the-cost)
with the same graphs, clocks, one-minute windows, 16 by 16 points and
one thread. Rotate the graph order for 16 blocks of four launches per
mode (ABBA, BAAB), pairing adjacent runs in either order. The table
gives median changes within 32 pairs. For each process, separate graph
load and the first call from the median and nearest-rank p95 of the
other 32 calls. CPU, wall time and peak RSS cover the whole process.
Both builds produced the same ordered digests for 25,344 cells per
mode, including 825 missing results.

| Input and strategy | Load | First | Warm p50 | Warm p95 | CPU | Wall | Peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A, single | −0.14% | −0.67% | −1.07% | +0.25% | −1.04% | −1.05% | −1.79% |
| A, batch | −0.20% | −0.98% | −1.20% | +0.36% | −0.60% | −0.62% | −1.72% |
| B, single | +0.24% | +0.32% | −0.20% | −0.65% | −0.21% | −0.31% | −0.03% |
| B, batch | −0.47% | <0.01% | +0.30% | +0.23% | +0.27% | +0.25% | +0.03% |
| C, single | −0.44% | −1.00% | −0.20% | −0.60% | −0.75% | −0.77% | −1.41% |
| C, batch | −0.16% | −0.37% | −0.33% | −0.67% | −0.58% | −0.64% | −1.44% |

The warm results vary in both directions. The three p95 increases
occurred in 17, 18 and 17 of 32 pairs in table order. Comparing each
binary to itself over the same blocks gave p95 changes between
−6.12% and +1.47%. An earlier 16-pair run had a +3.25% p95 change
in batch mode on C, which did not recur. Peak RSS on A and C fell
in all 32 pairs per mode. On B in batch mode, p50, p95, CPU and peak
moved up by at most 0.30%. We found no consistent change in warm
speed. The improvement measured here concerns temporary allocation
and the peak on two of these three inputs.

### Build with pedestrian boundaries

On 29 December 2026 compare `0a997f8` with the
[perimeter importer](../crates/kernel/src/street/build/areas.rs)
off and on. Build the same three private extracts with one PBF
reader on macOS arm64, ten logical CPUs, 24 GiB and Rust 1.97.1.
Use release binaries with HTTP enabled and file exports disabled.
A and C have one feed each. B uses six feeds including a corrected
archive that passes import checks. Rotate the first builder in each
of three rounds. Each cell gives the median for the previous revision,
current default and opt-in build, in that order. Disk shows
the default and opt-in sizes in bytes.

| Network | CPU s | Wall s | Peak MiB | Graph bytes |
| --- | ---: | ---: | ---: | ---: |
| A | 4.00 / 4.17 / 4.52 | 4.03 / 4.26 / 4.56 | 258.25 / 258.27 / 259.86 | 52,443,264 / 52,704,936 |
| B | 8.20 / 8.08 / 8.77 | 8.23 / 8.10 / 8.80 | 709.95 / 712.52 / 710.06 | 176,481,608 / 176,581,072 |
| C | 16.30 / 16.50 / 18.76 | 16.33 / 16.54 / 18.81 | 1,043.03 / 1,044.86 / 1,044.53 | 226,560,736 / 226,661,336 |

All default graph digests matched the previous builder. Each opt-in
graph also repeated exactly. Compared with the current default,
processing multipolygons added 8–14% CPU. The default took more CPU
than the baseline on A and C. Three rounds cannot distinguish small
changes from host variation.

To check the result, build street-only copies first. Read the
source independently with pyosmium. For every added way check the
outer role and pedestrian parent, then compare the multiset of
consecutive node pairs in both directions at stored precision.
All 29,408 directed segments matched, including vertices inside
the shape of an edge. Each existing edge retained its geometry.

| Network | Added ways | Added directed edges | Walkable after pruning | Existing edges restored for walking / cycling |
| --- | ---: | ---: | ---: | ---: |
| A | 373 | 8,626 | 8,196 | 106 / 46 |
| B | 105 | 3,406 | 3,360 | 60 / 0 |
| C | 155 | 3,136 | 3,044 | 12 / 2 |

Bicycle island removal counts walks. All new perimeter edges exclude
riding and driving. Car permissions stayed fixed everywhere.
Adding transit can split existing edges at different points. Trace
each split from its original start through the new vertices, remove
the inserted points and check both directions. All six transit builds
preserved the way, endpoints, shape and permissions of each source
edge. Count station pathways separately.

Repeat 120 fresh pairs per network, half with deadlines, then reverse
the requests in a fresh process. Order made no difference. With
estimates allowed, coverage and boarding counts stayed fixed across
policies. Of 360 replies, 352 matched completely. Three changed
the division between waiting and walking at identical clocks.
Five on A changed a start or end by 2–135 seconds. The
[largest gap](accuracy.md#test-a-pedestrian-perimeter) changed the
selected vehicles and the estimate flag. Treat the option as a
different access policy when comparing journeys.

### Import results on three extracts

On 28 December 2026 we compared the standalone release CLI before the
street and timetable changes (`c46fa21`) and after (`041660e`). The
host used macOS arm64, ten logical CPUs, 24 GiB and Rust 1.97.1. Four
alternating pairs per row gave the following medians. All eight builds
in each row produced the same graph bytes. The local harness used
the same process boundaries as the script above.

| Network | CPU s before → after | Elapsed s before → after | Peak MiB before → after | Graph MiB |
| --- | ---: | ---: | ---: | ---: |
| A · streets | 2.34 → 2.08 | 2.37 → 2.11 | 422 → 264 | 39.0 |
| A · streets and transit | 3.51 → 3.00 | 3.54 → 3.02 | 565 → 264 | 50.0 |
| B · streets | 3.10 → 2.68 | 3.13 → 2.73 | 551 → 310 | 59.7 |
| B · streets and transit | 10.89 → 7.28 | 10.94 → 7.32 | 1,801 → 754 | 168.3 |
| C · streets | 10.21 → 9.23 | 10.30 → 9.32 | 1,622 → 941 | 167.8 |
| C · streets and transit | 17.55 → 15.08 | 17.62 → 15.20 | 1,902 → 1,059 | 216.0 |

A and B use the private extracts in the [native study](#native-results-on-two-networks).
C is a larger regional extract with a single feed. The street-only
cases omit all schedules. The comparison covers [street compilation](../ARCHITECTURE.md#street-compilation),
[typed rows and streaming table import](../ARCHITECTURE.md#timetable-rows)
together. The native driver below has different setup costs. Use the
figures within each experiment.

## Compare journey matrices with single trips

After building the graph above, use the [deadline workload](../examples/deadlines.ndjson)
to compare the same 18 cells using full rows, compact rows and individual trips.

```sh
uv run --no-project --python 3.13 scripts/compare_journeys.py "$D/transfer.viafold" examples/deadlines.ndjson
```

Expect 12 trips and six missing cells. The [comparison](../scripts/compare_journeys.py)
checks axis order, all status values, both clocks, duration, walking,
boardings and estimates. For compact rows it derives the expected
nullable seconds and both index lists from the full result.
It stops on the first differing row. It
recognizes only the documented strict rejection as an estimated-only
cell. Each other search error fails the comparison.

To use another network, replace the example with one
[journey matrix](protocol.md#journey-matrix) request per line. Use
synthetic or public points on the same calendar. Each run starts a new
process including graph loading. The three operations rotate through
first, second and third place over three runs by default. Set `--repeats` for longer tests. Elapsed time includes
the client and pipes. CPU and peak RSS exclude the Python caller.
The tool keeps two digests per row without printing inputs or paths.
Each method handles different response volumes. Compare times on the
same host and check coverage before drawing conclusions.

### Compare compact journey rows

Use the [duration operation](protocol.md#duration-only) when the clocks,
walking time and boarding count would go unused. The benchmark compares
two outputs from the same search. Each held the same graph resident
through one workload. The time to read, decode and check the replies
affects elapsed time. The child CPU and peak RSS columns exclude that
Python work. Sizes include newlines and the final record.

On 29 December 2026 use the duration change based on `e698c5f`,
Rust 1.97.1, the [HTTP release build](reference-checks.md#routing-setup)
and Python 3.13 on macOS ARM64 with ten logical CPUs and 24 GiB.
The executable was 9,018,000 bytes. Graphs A, B and C occupied
50.0, 168.3 and 216.1 MiB respectively. The generated grid occupied
15,328 bytes. Both matrix calls use the same graph on disk.

| Full → duration, six runs each | Reply bytes | CPU ms | Elapsed ms | Peak RSS MiB |
| --- | ---: | ---: | ---: | ---: |
| A, 504 cells | 61,393 → 12,310 | 120.6 → 118.4 | 90.0 → 87.6 | 73.81 → 73.88 |
| B, 504 cells | 47,302 → 12,532 | 868.4 → 861.9 | 627.0 → 618.5 | 261.09 → 261.30 |
| C, 504 cells | 40,996 → 12,596 | 240.8 → 241.1 | 196.7 → 196.5 | 270.98 → 270.97 |
| Generated grid, 65,536 cells | 5,929,949 → 463,099 | 9.72 → 4.54 | 64.34 → 11.55 | 6.78 → 5.97 |

On A, B and C the requests use six synthetic origins and six destinations
plus an unlinked column. For each direction use a strict search at
28,799, 28,800 and 28,800 with one worker, then allow estimates at
30,059, 30,119 and 30,059 with four workers and a 42-cell budget.
Allow 20 minutes per walk, 120 minutes per trip and three rides.
No random draws are involved. A total of 930 times, 330 strict
rejections and 252 unreachable cells matched independent `route`
calls. Replies shrank by 69–80%. On these small matrices the searches
dominate. Differences in CPU were under 2% and two RSS peaks rose.

The grid tests the request limit with one block and 64 different
departure times. All 43,344 trips and 22,192 unreachable cells agreed
with individual calls. Recreate it from the example above.

```sh
uv run --no-project --python 3.13 python -IB - > "$D/dense.ndjson" <<'PY'
import json
from pathlib import Path
q = json.loads(Path("examples/deadlines.ndjson").read_text().splitlines()[1])
q["origins"] = [[-77.05 + i / 100000, 38.9] for i in range(16)]
q["destinations"] = [
    [-77.03, 38.91 - i / 100000] for i in range(63)
] + [[0, 0]]
q["at_s"] = list(range(28690, 28754))
q["limits"]["threads"] = 1
q["cell_budget"] = 65536
print(json.dumps(q))
PY
uv run --no-project --python 3.13 scripts/compare_journeys.py "$D/transfer.viafold" "$D/dense.ndjson" --repeats 6
```

A separate replay compared the previous full matrix (`e698c5f`),
the new full matrix and compact output. Rotate those three processes
over six trials. Keep each open for six passes. Read and hash each
line, parsing only the end record. The first pass includes loading.
Warm time is the median of the next five passes, then the median
across trials. CPU, elapsed time and RSS cover the complete process.

| Grid, 65,536 cells per pass | First ms | Warm ms | CPU ms | Elapsed ms | Peak RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous full | 8.26 | 6.47 | 40.41 | 41.67 | 8.52 |
| One reusable row, full | 8.38 | 6.45 | 40.74 | 42.03 | 7.06 |
| One reusable row, duration | 4.09 | 2.28 | 15.81 | 16.78 | 6.25 |

Full outputs stayed byte-identical across versions on all four
workloads. Warm full passes on A, B and C changed from 55.38, 530.05
and 84.78 ms to 55.38, 529.51 and 84.65 ms. On these inputs even the
compact output took 55.21, 529.62 and 84.27 ms. The grid stresses
output volume and cannot predict journey latency on a larger network.

### When a matrix can skip a walk

The [access extent](../crates/kernel/src/street/p2p/area.rs)
records how far each origin search actually went. It can rule out a
direct walk to a different segment if both ends are outside that area.
A destination inside the area still needs a street search.

These measurements compare `22e8baa` with the extent check enabled on
the same saved graphs. We used one release worker on macOS arm64,
one process per matrix and four alternating pairs per row. The street
and transit inputs are private. The first two networks had projected
schedules and synthetic coordinates. The last two rows used a sample
of public station entrances on the same North American network. See
the [street-only test](../tests/journey_matrix.rs) for a reproducible
correctness check on generated data.

| Workload | Found / cells | CPU s before → after | Elapsed s before → after | Peak MiB before → after |
| --- | ---: | ---: | ---: | ---: |
| Network A, 32 × 32 | 840 / 1,024 | 1.848 → 0.298 | 1.852 → 0.300 | 86.3 → 86.2 |
| A with turns, 20 × 20 | 361 / 400 | 1.116 → 0.431 | 1.120 → 0.434 | 87.6 → 87.4 |
| A, three arrival deadlines | 2,520 / 3,072 | 2.574 → 0.983 | 2.578 → 0.986 | 86.2 → 86.0 |
| Network B, 20 × 20 | 380 / 400 | 1.235 → 0.936 | 1.243 → 0.941 | 318.6 → 318.6 |
| Station entrances, 16 × 16 | 240 / 256 | 0.537 → 0.283 | 0.540 → 0.286 | 343.7 → 343.5 |
| Same entrances, wheelchair profile | 240 / 256 | 0.473 → 0.242 | 0.476 → 0.244 | 341.5 → 341.3 |

The table shows medians including graph load. All output bytes matched.
We allowed 20 minutes per walk, three boardings and 120 minutes in
total. The benefit depends on the distribution of points. In three
additional pairs on A, all 1,024 nearby pairs were reachable and
median CPU changed from 0.261 to 0.245 seconds. With 30 minutes for
the direct walk and 20 for access the check was inapplicable. CPU
was 3.754 and 3.757 seconds on that workload.

## Compare native journeys

The [route driver](../scripts/compare_routes.py) runs two command-line
programs on the same [synthetic requests](../examples/routes.ndjson).
It reports aggregate measurements. It never writes requests or prints
paths, coordinates, trip IDs or response hashes. Use trusted, same-day
workloads and immutable copies of the input data.

### Check a Viafold change

Build the example network at the top of this page. Keep a second release
executable as `BASELINE`. Both programs must read the same graph format.

```sh
uv run --no-project --python 3.13 python -IB scripts/compare_routes.py \
  "$D/transfer.viafold" examples/routes.ndjson --baseline "$BASELINE"
```

The driver compares every response byte, including geometry and timing
evidence. The first changed response fails the run. To test a binary
against itself, set `BASELINE=target/release/viafold`.

To investigate a deliberate policy change, add `--compare-coverage`.
This reports gained and lost journeys and clock differences.
`changed_replies` counts all changed responses, including different
geometry with unchanged clocks. Each
binary must still return identical bytes across its own repetitions.
Review the changed journeys separately before accepting the change.
Use the default strict comparison for performance work.

### Measure walking ties

To isolate [the walking preference](protocol.md#prefer-less-walking),
run the **same binary** twice per pair. Use transit cases only.

```sh
uv run --no-project --python 3.13 python -IB scripts/compare_routes.py \
  "$D/transfer.viafold" examples/routes.ndjson --compare-walking
```

The driver fails if coverage, departure, arrival or boarding count
changes, or walking increases. The `walking` record totals seconds
saved on foot, extra waiting and waiting saved for trips with less
walking. It also counts changes in estimate status across all trips.
A later boarding on the same vehicle can reduce both walking and
riding time. Extra waiting can therefore exceed the walking saved.

On 29 December 2026 compare off → on with the preference patch based
on `c1ce9cd`, the [same host and graphs](#compare-compact-journey-rows)
and five alternating pairs of fresh processes. Use four passes of
96 requests, half in each direction. CPU, elapsed and first reply
include graph loading. Warm latencies pool the last three passes.
A–C use the [native requests](#measure-entrance-walks).

| Graph | CPU ms | Wall ms | Peak MiB | First ms | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| L | 8.8 → 8.2 | 18.2 → 17.1 | 5.8 → 5.8 | 2.77 → 2.56 | 0.021 → 0.019 | 0.024 → 0.022 |
| D | 8.4 → 8.5 | 17.4 → 17.3 | 5.7 → 5.7 | 2.66 → 2.72 | 0.020 → 0.020 | 0.023 → 0.022 |
| F | 19.1 → 19.2 | 29.5 → 29.8 | 6.0 → 6.0 | 2.46 → 2.66 | 0.058 → 0.057 | 0.065 → 0.064 |
| A | 597.5 → 601.8 | 622.1 → 626.1 | 77.2 → 77.2 | 31.01 → 31.19 | 0.811 → 0.816 | 3.207 → 3.219 |
| B | 2548.8 → 2615.3 | 2628.0 → 2693.4 | 256.0 → 256.0 | 101.34 → 102.05 | 6.495 → 6.571 | 8.465 → 9.234 |
| C | 632.3 → 599.1 | 661.9 → 627.4 | 271.0 → 271.0 | 109.34 → 109.64 | 0.802 → 0.713 | 3.109 → 3.140 |

For L, D and F build `grid.osm.pbf` with the indicated [fixture](../tests/fixtures).
Use 15 July 2026 and 48 consecutive clocks 11 seconds apart from
each start. Keep the driver's 20-minute walk, three boardings,
120-minute trip, zero margins and permission to use estimates.

| Graph | Feed | Origin → destination | Departure start s | Deadline start s |
| --- | --- | --- | ---: | ---: |
| L | `loop.zip` | [−77.044, 38.905] → B | 27,000 | 30,001 |
| D | `dense_frequency.zip` | A → H:1 | 27,000 | 30,600 |
| F | `loop_frequencies.zip` | A → B | 25,920 | 30,601 |

L saved 732 walking seconds and added 972 waiting seconds on each
of its 48 forward requests. D has departures every second. F mixes
several headways. Neither changed any walking total. The larger B
panel used 2.6% more CPU with the option and warm p95 rose 9.1%.
These workloads cannot bound the number of labels for other feeds.

Of 267 common journeys on A–C, 30 saved 7,808 walking seconds in
total. Of those, 28 added 5,526 waiting seconds and two saved 391.
One journey switched to a qualified clock with estimates enabled.
With estimates disabled, 15 of 124 published journeys saved walking
time. All 45 shorter walks matched the full time, transfers and walk
search. The two policies preserved both clocks and boarding counts.
A further 195 deadline checks replayed the chosen departure and the
following second. [Kernel tests](../crates/kernel/src/options/search/sweep/tests.rs)
include direct walks and compare grouped departures with unpruned
searches over 13 timetables.

The default remained byte-identical to the build before this option.
On A, B and C respectively, four process pairs and three passes gave
0.473 → 0.465, 1.918 → 1.914 and 0.519 → 0.541 CPU s. Elapsed time
was 0.493 → 0.484, 1.976 → 1.970 and 0.541 → 0.565 s. Peak RSS
was 77.6 → 77.3, 256.5 → 255.9 and 271.4 → 271.1 MiB. Warm p95
was 3.19 → 3.16, 8.30 → 8.38 and 3.17 → 3.23 ms. The option
itself and the change to the default path have separate controls.

### Read the result

- `coverage` separates missing and shared journeys. For shared ones
  compare the arrival clock on a departure request or the departure
  clock on an arrival request. A better clock alone cannot validate a path.
- `--repeats` counts fresh process pairs. Their order alternates.
  `--passes` counts complete traversals per child. One pass produces
  no replay statistics. Report the first response including startup,
  the rest of the first pass and all later replies separately. A first
  pass can itself include repeated points.
- CPU is the child process's user and system time. Peak bytes come
  from `wait4`. Elapsed time includes the parent, pipes and response
  checks. The report uses process medians and pooled response latencies.
  One request is in flight at a time. Both releases use one worker.

## Compare one client with four

The [HTTP workload tool](../scripts/measure_http.py) starts its own
loopback server. By default it assigns one worker per client, up to
eight. Keep the graph, inputs and total number of requests fixed.
The driver accepts all [read-only operations](http.md#send-one-query).
It checks the complete response, including the final count. A supply
query can legitimately return zero rows when no departure falls in
the selected band. Manual refresh and file export require the local
stream. Use the same `D` as above.

```sh
cat examples/transfer.ndjson examples/deadlines.ndjson > "$D/mixed.ndjson"
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 1 > "$D/serial.json"
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 4 --reference "$D/serial.json"
```

The example sends five requests in a serial reference pass. Eight
warm passes add 40 requests split evenly across clients. A different
workload, changed response, incomplete stream, HTTP failure or query
error stops the comparison. A null result is valid and must stay null.
The two fingerprints cover request lines and ordered response bytes.
Use non-sensitive inputs and keep the reports private.

Use `--passes` to change the total number of warm passes. With the
default schedule, choose a positive multiple of the client count.
Each client rotates through the same lines, reusing its HTTP connection.
End-to-end times include connection setup, reading and decoding on
the client. The p50,
p95 and p99 are nearest-rank percentiles across warm requests. CPU, page
faults and peak RSS cover the server's whole lifetime, including
graph loading and the serial reference. Measure steady-state memory
separately. Repeat with the order reversed before comparing timings.
The small fixture tests correctness and has too little work to measure
city-scale throughput.

### Send one request to all clients together

The default rotation lets each client start on a different line. Use
`--synchronize-clients` to exercise simultaneous requests for the same
data. One round starts all clients on one line. The next starts when
all have verified their replies. With four clients and eight passes,
each line in the file runs in two rounds of four requests.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 4 --passes 8 \
  --synchronize-clients --reference "$D/serial.json"
```

[Compare two binaries](../scripts/compare_http.py) with the same flag
to sample this schedule in both. Alternate policies or dates between
lines to trigger cache misses. The driver reports synchronization in
the output and checks that both schedules match. The elapsed time
includes waiting for the slowest client in each round. Individual
request times exclude the wait for the round to start. A failure
interrupts the other clients at their next synchronization point.

[Compare shared service indexes](measurements/service-index.md)
with changing service dates, interpolation rules and walking speeds.
Keep independent arrivals as a control.

### Exercise excess demand

For six matrices per pass on three transit graphs, see
[sharing routing threads](measurements/concurrent-routing.md).
The comparison varies the number of callers independently of
the routing threads available to all clients. [Compare partial
worker availability](measurements/worker-availability.md) to check
the effects of refused thread starts separately from query admission.
[Check the HTTP workers](measurements/http-workers.md) for a
failure after admission, slot reuse, worker expiry and shutdown.

Use `--clients` for 1 to 64 simultaneous callers and `--workers` for
1 to 8 admitted requests. To hold the number of routing threads
constant, specify [a total including workers](http.md#capacity-and-privacy).
For example, continue with the same five input lines and serial report.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 16 --workers 4 \
  --routing-threads 4 --passes 16 --retry-busy 100 --reference "$D/serial.json"
```

The example verifies 80 completed warm requests. The number of
attempts can be higher. A successful response must match the serial
bytes, including the final frame. By default any 503 fails the run.
With more clients than active and waiting slots, set a positive
`--retry-busy` count
up to 100 per request. The client recognizes only the exact admission
refusal, reconnects and waits between half and all of a delay which
doubles from 1 to 64 ms. Stagger delays by client. After the last
allowed retry a refusal fails the run. Snapshot errors, interrupted
uploads and incomplete responses always fail.

`warm_requests_verified` counts completions. Add
`warm_busy_responses` to obtain `warm_attempts`. Latencies include
backoff and reconnection. These are closed-loop clients. Each waits
for an answer before sending its next request. To study overload,
report refusals alongside p95 and p99. A low latency observed only
on the admitted attempts would hide the time a caller spends waiting.

For [small HTTP writes](measurements/container-http.md), compare two
runs of `measure_http.py` with and without `--tcp-nodelay on`. An
omitted flag records `server_default` and works with older commands.
The paired driver below accepts the same options. Choose settings
supported by both binaries. Omit `--routing-threads` to compare their
server defaults. The driver checks the same worker, queue, retry,
TCP and thread settings within each client group and adds the counts over all process
pairs in `warm_totals`. The tail and admission counts are diagnostic.
The optional regression budget still tests CPU, peak RSS, p50 and p95.

### Compare a bounded wait with immediate refusal

Keep the same server binary, worker count, thread limit, clients and
retry allowance. Run with the queue disabled, then repeat with
[`--queue-timeout-ms`](http.md#absorb-a-short-burst). Alternate which
goes first. In the previous example four extra callers can wait, so
eight clients can test this configuration without retries.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 8 --workers 4 \
  --routing-threads 4 --queue-timeout-ms 10000 --passes 16 --reference "$D/serial.json"
```

Any refusal fails this run. For more clients than active and waiting
slots combined, set a positive retry count. Compare completed work,
the number of retries and the spread of response times. A lower p99
can coincide with a higher median.

To vary the number of waiting places independently of the workers,
set `--max-queued` together with the timeout. The following run admits
up to eight active requests and 24 waiters. It checks all 160 warm
responses against the serial run without retrying refusals.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 32 --workers 8 \
  --routing-threads 8 --queue-timeout-ms 10000 --max-queued 24 \
  --passes 32 --reference "$D/serial.json" --by-operation
```

When comparing queue sizes, run the single-binary driver twice with
the same retry allowance. The paired binary comparison requires the
same settings on both sides.

### Schedule arrivals at a fixed rate

A client that waits for each response slows down when the server does.
To keep offering the same number of queries per second, use the
[fixed schedule](../scripts/http_rate.py). Run the [serial example](#compare-one-client-with-four)
first, then try the same file at 500 arrivals per second. Repeat
without the two queue flags to test immediate refusal.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 32 --workers 2 \
  --routing-threads 2 --queue-timeout-ms 100 --max-queued 1 \
  --passes 48 --rate-hz 500 --budget-ms 1000 \
  --reference "$D/serial.json" --by-operation
```

The driver repeats the input lines in order. Schedule call number
`i` at `start + i / rate_hz` seconds, starting at zero. Each call
has until its scheduled time plus `budget_ms`, inclusive. The
budget measures a caller objective. In-flight requests run through
verification even if they finish late. The socket timeout and
server limits still apply. A transport error, changed result or
incomplete stream fails the run.

Specify both options with integer values, 1 to 1,000,000 arrivals
per second and 1 to 86,400,000 ms. Use 1 to 64 clients and up to
250,000 scheduled calls. Each client permits one outstanding call
on its own connection. Any positive pass count within this limit
works. Leave retries, synchronization and admission timing off.

Read `arrival_counts` overall and, with `--by-operation`, for each
operation and journey direction. Check these counts before comparing
latencies.

| Count | What it includes |
| --- | --- |
| `scheduled` | All input lines multiplied by the number of passes |
| `expired_before_send` | The driver missed the deadline before starting the call |
| `client_full` | The driver had no free client at dispatch |
| `work_limited` | The [caller budget](#limit-the-work-in-flight-at-the-caller) could not cover the request |
| `sent` | Attempts that reached the HTTP client, including explicit refusals |
| `busy` | Viafold refused admission |
| `verified` | Complete responses matching the reference |
| `on_time` and `late` | Verified responses inside and outside the budget |

Divide `on_time` by `scheduled` for the fraction of demand met.
The driver never queues excess calls for later. `max_outstanding`
counts reserved clients, including calls waiting to start.
`elapsed_s` runs through the final outstanding reply. A fresh
serial pass checks recovery and reports `recovery_requests_verified`
and `recovery_ms` separately.

The p50, p95 and p99 use nearest rank in milliseconds. `dispatch`
measures the delay from schedule to start or drop for every arrival.
`request` measures from start to verification and `total` from
schedule to verification for successful calls, including late ones.
A missing percentile is null. A low p95 with many refused or
unsent calls can reflect a different mix of completed requests.

[Compare four waiting policies](measurements/http-rate.md) on three
graphs and [check recovery](measurements/http-rate.md#sustain-the-load-for-one-minute)
after offering 30,720 calls to each process. Repeat with
[changing locations, request sizes and disconnects](measurements/http-recovery.md)
and account for memory retained after the last client leaves.
Run the packaged command with [fixed](measurements/http-rate.md#check-the-packaged-command)
and [changing requests](measurements/http-recovery.md#vary-the-requests-to-the-packaged-command).
For Python, [share the installed wheel between readers](measurements/graph-admission.md#share-the-installed-wheel-between-readers)
and check partial streams as well as complete responses.

### Limit the work in flight at the caller

Repeat the [fixed schedule](#schedule-arrivals-at-a-fixed-rate).
Keep the server and offered calls the same. First leave the caller
limit off. Then add `--work-unit pairs --max-work 16` to hold at most
16 requested origin–destination pairs across all outstanding calls,
counting each time separately.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 32 --workers 2 \
  --routing-threads 2 --queue-timeout-ms 100 --max-queued 1 \
  --passes 48 --rate-hz 500 --budget-ms 1000 \
  --reference "$D/serial.json" --by-operation \
  --work-unit pairs --max-work 16
```

Choose one [counting rule](../scripts/http_work.py).

| Unit | Charge per request |
| --- | --- |
| `calls` | One for any supported HTTP query |
| `endpoints` | Starting points × supplied times |
| `pairs` | Origins × destinations × supplied times |

For the last two rules, a `route` always counts as one. A `matrix`
starts at the origins and uses `departures_s`. A `journey_matrix`
or `journey_durations` request uses `at_s`. It starts at the
destinations for `arrive_by` and at the origins otherwise.
Count repeated entries. Use explicit times without sampling. Other
operations require `calls`. The two options go together. Each
individual request must fit the limit or the test fails before launch.

For example, the [first deadline matrix](../examples/deadlines.ndjson)
has two origins, two destinations and three deadlines. It costs
six starting points or 12 pairs. With a limit of 16 pairs, another
such matrix must be skipped while the first is outstanding. A
four-pair matrix can still fit.
The driver reserves the charge before dispatch and returns it when
it collects the result, including a refusal. A call that would exceed
the limit is skipped without waiting. Deadline expiry and the client
count limit take precedence. No server setting changes.

Compare `peak_work` with `max_work`. Check `largest_request_work`
and `largest_requests` for all calls tied at the maximum charge.
A short average wait can hide a long run of missed deadlines.
Compare `longest_missed_run` overall, by operation and within this
largest group. It counts consecutive scheduled calls in the group
that did not return a verified reply in time, including calls skipped
at the source. It follows scheduled order even when replies arrive
out of order. An input count alone cannot predict routing cost.
[Compare the limits on three graphs](measurements/work-admission.md).
Check the [largest requests](measurements/work-admission.md#check-the-largest-charges)
before choosing a budget.

### Reclaim every worker after a disconnect

Use the [same graph, mixed requests and reference](#exercise-excess-demand)
as the admission check. The [recovery test](../scripts/http_recovery.py)
requires one client per worker and a queue large enough for a second
group of that size. The following example disconnects all eight clients
2 ms after the last HTTP 200 header.

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 8 --workers 8 \
  --routing-threads 8 --queue-timeout-ms 5000 --max-queued 8 \
  --passes 64 --reference "$D/serial.json" --disconnect-after-ms 2
```

Each worker receives the same line in a burst. After all workers grant
admission, send the bodies. Wait for the response headers, delay and
close the sockets without consuming the results. On connections opened
before the burst, send one inventory request header per worker. Hold
back **all** inventory bodies until every worker has admitted a
replacement. One fast worker cannot answer several probes this way.
Verify each inventory and repeat the serial pass after the last burst.

| Reported times | Interval |
| --- | --- |
| `response_headers` | First upload body to last HTTP 200 header |
| `observed_delay` | Last header to start of shutdown |
| `first_admission`, `last_admission` | Start of shutdown to first and last HTTP 100 for replacements |

Read p50, p95 and p99 in milliseconds across bursts. The last interval
includes client, socket and scheduler work. A fast request can finish
before the disconnect. Vary the delay and compare it with the duration
of a complete query. Use kernel tests to verify where a worker stops.
The driver counts only inventory and serial replies as verified.
A refusal, timeout or changed reply fails the test.

Use 0–10,000 ms below the socket timeout. In this mode `--timeout-s`
also sets the server query deadline. Use 1–8 workers, a multiple of
clients for passes, up to 16 MiB of input and at most 4,096 calls
across the passes. Keep retries, admission timing, fixed arrivals,
synchronization and operation reports in separate runs.

[Compare dropped and completed requests](measurements/disconnect.md)
with one and eight workers and two delays.

[Repeat during timetable selection](measurements/disconnect.md#stop-while-selecting-the-timetable)
with no deliberate delay before closing the original sockets.

### Measure time to admission

To separate the wait for a worker from end-to-end response time,
run the [single-binary driver](../scripts/measure_http.py) with
`--measure-admission`. Use the same input and serial reference as
in the [overload example](#exercise-excess-demand).

```sh
uv run --no-project --python 3.13 python -IB scripts/measure_http.py \
  "$D/transfer.viafold" "$D/mixed.ndjson" --clients 32 --workers 8 \
  --routing-threads 8 --queue-timeout-ms 1000 --max-queued 8 \
  --retry-busy 100 --passes 32 --reference "$D/serial.json" \
  --by-operation --measure-admission
```

The client sends headers with `Expect: 100-continue`. Viafold starts
reading the body only after reserving a worker. For a completed call,
measure from the first attempt through receipt of the complete
`100 Continue` response. This includes connection setup, transport,
client scheduling, refusals and backoff. A busy reply can be retried
only before the client sends the body. An error after admission
fails this check.

`warm_admission_p50_ms`, `warm_admission_p95_ms` and
`warm_admission_p99_ms` report these waits in milliseconds. Use
`--by-operation` to see them for each request type too. The full
latencies still include the final response and its validation.
The extra round trip affects service time. Compare waiting times
between runs with this option on both sides. Use ordinary uploads
to measure the cost of the application workload.

[Compare 16 and 32 clients](measurements/concurrent-routing.md#hold-one-waiting-request-per-worker)
on three networks with and without a one-second wait.

[Compare waiting capacity](measurements/http-admission.md) with eight
workers and 16, 32 or 64 callers. Separate the wait before an upload
from the full response.

[Measure concurrent calendar replacements](measurements/concurrent-routing.md#read-calendars-during-a-replacement)
with one anchor, a single change of date and alternating anchors.

[Measure destination reuse](measurements/destination-bounds.md)
with independent calls, synchronized clients and a changing service.

[Measure simultaneous misses](measurements/destination-builds.md)
when the first search is still preparing its destination.

[Limit connections before admission](measurements/concurrent-routing.md#limit-accepted-connections)
and compare idle sockets with bursts of active requests.

[Measure a sustained Python workload](measurements/python-readers.md)
with abandoned iterators, rejected queries, closed sockets and idle workers.

[Measure matrix walking memory](measurements/matrix-walks.md).
Separate live allocations from process RSS, then compare local walks,
long walks and departure windows.
[Compare point access](measurements/point-access.md) at the last
reachable second, under mixed load and during simultaneous walks.

[Measure the shared departure index](measurements/matrix-clocks.md)
using the same mixed workload. Check memory after idle and compare
matrix latencies separately from both journey directions.

### Detect performance regressions

See the [public performance history](https://tonifdezg.github.io/viafold/)
for [paired checks](performance.md) on the versioned synthetic workloads.
The procedure below lets you test your own workload privately.

Run [the paired HTTP check](../scripts/compare_http.py) on Linux or
macOS with Python 3.13. Use two release binaries, the same saved graph
and the same private NDJSON requests. The following self-check exercises
the process driver on generated data. Replace `BASELINE` with the
previous binary for a comparison.

```sh
D=$(mktemp -d)
BASELINE=target/release/viafold
uv run --no-project --python 3.13 python -B scripts/make_spaced_grid.py "$D/grid" --side 32
target/release/viafold build "$D/grid" "$D/grid.viafold"
uv run --no-project --python 3.13 python -IB scripts/compare_http.py \
  "$D/grid.viafold" "$D/grid/mixed.ndjson" --baseline "$BASELINE" \
  --clients 1 4 --passes 4 --repeats 6 --by-operation
```

Choose `--side` from 8 to 512. Adjacent shape points change the high
word of at least one coordinate. Ten points lie between crossings.
The generated files `fixed.ndjson` and `mixed.ndjson` each contain 24
walks with alternating departures and deadlines. The first uses
4.5 km/h. The second cycles through 3.6, 4.5 and 5.4 km/h. The graph
stresses geometry loading and contains no transit.

Each pair launches a fresh process for each binary. Finish every
pair at one client count before switching to the next. Alternate
which binary goes first within each group. The JSON report records
this design as `"order": "grouped_by_clients"`. Older multi-client
reports lack this field and can show a [run order effect](#control-for-http-run-order).
Use an even number of pairs for equal counts of each order. Compare
a binary to itself on the same host before setting a budget.

Every warm request must match its serial response. The full response and request
fingerprints must also match across **all** processes, including across
client counts. The driver checks binary and graph fingerprints before
and after the experiment. Keep these reports private. Hashing reads
the graph before opening it, so startup represents a fresh process
with a potentially warm file cache.

On a controlled host, add `--max-regression-pct` with the largest
permitted percentage increase. The driver exits unsuccessfully if
the median of paired candidate-to-baseline ratios exceeds that limit
for CPU time, peak RSS, warm p50 or warm p95 at any client count.
It checks unrounded ratios. A value of zero permits equality. The
reported change can differ from the ratio of the two column medians.
Inspect launch, first pass, throughput and warm elapsed time separately.
Without a budget, resource measurements are descriptive. A changed
answer, invalid measurement or failed process always fails the run.
CI exercises the driver against itself on a small grid and tests the
threshold decisions with known measurements. Shared runners are not
a suitable source of release thresholds.

#### Compare operations within a workload

A fast, frequent call can hide a regression in a less common query.
Pass `--by-operation` to either HTTP driver to keep the overall
measures and add one `by_operation` entry for each operation. For
`route`, `plan`, `via`, `journey_window`, `journey_matrix` and
`journey_durations`, read the query clock too. A missing or false
`arrive_by` gives the suffix `.depart_at`. A true value gives
`.arrive_by`. Pool other options within the same group. To compare
travel policies, run a separate workload for each.

Each warm latency includes any retries for that request. Each group
reports verified requests, busy responses and total attempts. The
group counts must add up to the process totals. Compute nearest-rank
p50, p95 and p99 separately within each process, then compare the
matched pairs. Check sample counts first. With fewer than 100
observations the p99 is the slowest request. See the [longer
repeat](measurements/matrix-clocks.md#repeat-the-tail-measurements).

With `--by-operation`, the budget also applies to p50 and p95 in
each group. For example, `route.arrive_by.warm_p95_ms` in
`regressions` identifies the deadline group. Use p99 as a diagnostic.
CPU and peak RSS refer to the whole process. All clients share the
same workers, caches and graph.

### Concurrent requests across networks

For several graphs running **at the same time**, compare
[separate processes, a shared directory and a combined graph](measurements/independent-graphs.md).
That test holds total capacity constant and checks each graph’s
latencies, eviction and replacement.
[Compare per-ID admission](measurements/graph-admission.md)
under a fixed arrival rate, then [repeat a full queue with abandoned
uploads](measurements/graph-admission.md#exercise-a-full-queue).
The following comparison runs one network at a time.

On 29 December 2026 repeat the [compact street storage](#compact-street-geometry)
comparison from `285432d` to `d45ba67`. Use the same graphs, host
and HTTP release settings, Python 3.13 and five alternating process
pairs per row. The executables ran sequentially. Every server first
answered 24 requests serially. Then it answered the same 96 requests
with either one worker and client or four of each. The clients rotate
their first request. Check the entire response against the first
process as well as against the server's serial pass.

For each graph, select cases `4*i + i%2` from the 96
[transit requests](#measure-entrance-walks) for indices 0 to 23.
This gives 12 departures and 12 deadlines. Allow estimates, interpolate
by stop, use full headways, zero boarding slack, a 120 s margin after
the transfer minimum and 120 s for subway access. Apply intersection
costs. Use 20 minutes walking per leg, 120 minutes overall and three
boardings. The fixed workload uses 4.5 km/h and `walk_speed` station
timing. The mixed workload cycles through 3.6, 4.5 and 5.4 km/h with
`otp` station timing. These workloads differ in both speed and timing
policy. Compare the binaries within each row.

All 14,400 responses agreed. The table shows medians across processes
with four clients. CPU includes startup and the serial pass. Elapsed
time, throughput and p95 cover only the warm requests.

| Graph and walk | CPU s | Peak MiB | Warm s | Requests/s | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A fixed | 1.50 → 1.79 | 105.0 → 96.6 | 0.31 → 0.35 | 307 → 274 | 38.0 → 43.5 |
| A mixed | 3.86 → 4.04 | 112.7 → 105.4 | 0.84 → 0.86 | 114 → 112 | 62.3 → 63.8 |
| B fixed | 2.67 → 2.36 | 281.7 → 269.9 | 0.54 → 0.52 | 179 → 186 | 42.6 → 38.1 |
| B mixed | 6.52 → 6.60 | 299.3 → 289.7 | 1.43 → 1.46 | 67 → 66 | 86.8 → 87.9 |
| C fixed | 1.98 → 2.05 | 324.1 → 287.0 | 0.20 → 0.22 | 488 → 444 | 17.4 → 19.1 |
| C mixed | 11.01 → 11.01 | 317.2 → 279.8 | 4.91 → 4.89 | 19.6 → 19.6 | 917.1 → 913.2 |

With one client, the corresponding peak savings ranged from 6.2 to
37.5 MiB. CPU changes ran from a decrease of 9% on A mixed to an
increase of 12% on C mixed. The storage change consistently saved
memory on these three inputs. Timings varied substantially between
repetitions. There is no general speedup and the p95 target remains
open.

The [generated grid](#detect-performance-regressions) exposes a memory
regression. At side 320 the saved street-only graph occupies 72,724,928
bytes. It contains 102,400 crossings and 2,041,600 intermediate points.
Repeat the same five pairs on its mixed workload. All 2,400 responses
match. At four clients peak RSS **increased** from 122.45 to 136.69 MiB,
CPU from 29.8 to 36.7 ms and time to listen from 24.6 to 31.7 ms.
Warm elapsed time fell from 6.67 to 6.59 ms. At one client peak RSS
increased from 122.28 to 136.55 MiB. The decoder temporarily holds
the packed and expanded points together when investing in a prefix
index would not save space.

#### One and four clients on the same revision

On `5473757` repeat all eight workloads with five fresh processes per
client count. Alternate client counts between repetitions. Use the
same input order and verify every warm response against the serial
pass and every pass against the initial fingerprint. The serial pass
starts when the server is listening. Times for launch, serial pass
and warm p95 are in ms. CPU and peak RSS cover the server's lifetime.
These measurements used a separate run. Compare one → four clients
within a row.

| Graph and walk | Launch | First pass | CPU s | Peak MiB | Requests/s | Warm p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A fixed | 35.7 → 30.6 | 262 → 233 | 0.86 → 1.17 | 79.1 → 94.9 | 164 → 384 | 26.0 → 31.3 |
| A mixed | 40.1 → 27.0 | 574 → 445 | 2.04 → 2.78 | 79.7 → 102.9 | 66 → 156 | 33.4 → 49.4 |
| B fixed | 136 → 84.9 | 454 → 297 | 1.48 → 1.51 | 257.3 → 270.0 | 99 → 297 | 23.5 → 23.9 |
| B mixed | 131 → 90.0 | 871 → 727 | 3.80 → 5.64 | 263.9 → 291.8 | 34 → 76 | 47.8 → 77.5 |
| C fixed | 204 → 129 | 1,044 → 979 | 1.63 → 1.75 | 275.3 → 284.6 | 225 → 518 | 12.8 → 17.4 |
| C mixed | 160 → 111 | 1,586 → 1,415 | 5.71 → 5.47 | 278.4 → 287.9 | 23 → 34 | 158 → 598 |
| Grid fixed | 31.8 → 31.2 | 4.7 → 4.5 | 0.04 → 0.04 | 136.8 → 137.0 | 10,013 → 14,856 | 0.12 → 0.45 |
| Grid mixed | 31.3 → 31.1 | 4.5 → 4.5 | 0.04 → 0.04 | 136.8 → 137.0 | 10,196 → 14,209 | 0.12 → 0.47 |

All 9,600 replies matched their controls. Concurrency raised throughput
and warm p95 in every group. The station workload with changing speeds
had the largest increase in tail latency. Check the per-speed service
index and waiting for the shared transfer workspace separately.

## Compare travel-time surfaces

[Check the grid and every sample](measurements/surface-rows.md)
for multiple origins, repeated percentiles, missing cells and
zero-minute travel times. Separate the first grid linkage from
later searches. Check the [final geometry](computations.md#map-reachable-areas)
after comparing the minute values.

## Compare native routers

Use this check to isolate routing from Python, R, HTTP and the JVM.
The [executable](../examples/compare_kernels.rs) compares independent
calls with a batch on the same saved graph. Separate child processes
give each strategy its own peak memory measurement. See the [synthetic
reference cases](../tests/reference/README.md) for cell-level tests
against independent results. See [scheduled overtaking](measurements/matrix-schedules.md)
for paired runs on dense timetables and three independent networks.

Run on Linux or macOS with the `D/transfer` directory from the first
example. The small fixture verifies the setup and includes unreachable
cells.

```sh
cargo build --locked --release --no-default-features --example compare_kernels
uv run --no-project --python 3.13 python -IB scripts/compare_kernels.py "$D/transfer" examples/kernels.json --repeats 3
uv run --no-project --python 3.13 python -IB scripts/compare_kernels.py "$D/transfer" examples/fare-matrices.json --repeats 3
uv run --no-project --python 3.13 python -IB scripts/compare_kernels.py "$D/transfer" examples/wide-walks.json --repeats 3
```

For a larger test, point the [driver](../scripts/compare_kernels.py)
at a read-only directory with one PBF and static GTFS feeds. Keep the
[workload JSON](../examples/kernels.json) outside the input directory.

| Field | Meaning |
| --- | --- |
| `points` | 1–4,096 longitude, latitude pairs. These form both axes of a square matrix. |
| `date` | Service date as an integer in YYYYMMDD form |
| `departures_s` | 1–1,440 independent service clocks in 0–86,399 seconds, preserving repetitions |
| `threads` | 1–64 query workers. Graph construction uses the kernel defaults. |

The optional fields below apply to both execution strategies.

| Field | Meaning |
| --- | --- |
| `walk_minutes` | Positive walking limit in minutes. Defaults to 20. Access uses the smaller of this and the trip limit. |
| `trip_minutes` | Positive trip limit in minutes. Defaults to 120. |
| `walk_kmh` | Walking speed in km/h. Defaults to 3.6. Use at least 1 mm/s. |
| `time_window` | Positive minutes per call. Defaults to one. |
| `draws_per_minute` | Positive number of frequency or fare draws. Defaults to one. |
| `percentiles` | One to five integers in 1–99. Defaults to `[50]`. Results are sorted with duplicates preserved. |
| `fare` | Optional object with nonnegative `per_boarding` and `limit` in the same currency. Uses one price without transfer discounts. |

The [fare example](../examples/fare-matrices.json) checks 300 values
in each process. Five origins, five destinations, three clocks and
four percentile entries include a repeated point, clock and percentile.
The `cells` and `reachable` counts refer to individual percentile
values. The driver checks their order before hashing them. The generic
policy is created once after loading the graph. CPU and total elapsed
time include that setup.

The [wide walking example](../examples/wide-walks.json) uses the
whole 120-minute trip at 12 km/h for access. It checks 432 values
per process with a repeated point, an unlinked point, adjacent
departure seconds and a repeated departure. The small fixture checks
answers. Use larger street networks to measure memory.

All workloads use seed 1729 and a limit of three boardings. The
[kernel parameters](../crates/kernel/src/transit/matrix.rs) validate
the speed and clock range. Provision memory for a full square of
results and graph construction. Compilation occurs before measurement.

1. The driver builds and saves one graph in a temporary directory.
   It reports stop and pattern counts, street vertices and edges, saved
   bytes, build time and peak resident memory.
2. `single` calls the native point matrix function separately for
   every departure. `batch` uses the same Viafold
   graph and [retains access work](advanced.md#reuse-a-transit-query-across-departure-times).
   Initial preparation counts toward its first query.
3. The starting variant rotates each round. Each process hashes the
   presence flag and integer minutes of every cell in order. A changed
   value, missing cell, reachability count or shape stops the run.
   No input coordinates, paths or hashes appear in the report.
4. Compare `cpu_s` (user plus system time), `elapsed_s` and `peak_bytes`
   across complete child processes. These include startup, loading,
   hashing and shutdown. Individual call times exclude hashing and
   destruction of the result. `warm_s` and `warm_p95_s` use all calls
   after the first in each process. The p95 is nearest rank. Both are
   null for a single departure.

## Native results on two networks

Measured on 28 December 2026 with Viafold `c46fa21` on macOS arm64, ten logical CPUs, 24 GiB, Rust 1.97.1 and the
release command above. Each row summarizes six fresh query processes
with two workers. Ten departures per process included seven distinct
clocks and three repeats. Every variant returned identical minutes
and reachability, including the missing cells.

| Network and variant | CPU s | Elapsed s | Peak MiB | Load ms | First ms | Warm p50 / p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A · single | 1.099 | 0.595 | 92.8 | 20.9 | 89.7 | 52.8 / 58.9 |
| A · batch | 0.550 | 0.295 | 92.4 | 21.0 | 89.5 | 19.7 / 20.4 |
| B · single | 1.638 | 0.916 | 325.7 | 79.2 | 87.2 | 82.2 / 89.4 |
| B · batch | 1.544 | 0.850 | 325.0 | 77.7 | 88.0 | 74.3 / 81.0 |

Network A used one feed, 2,900 stops and a synthetic 200 by 200 grid.
It returned 332,344 reachable cells out of 400,000 per process.
Network B included headways, six feeds, 23,213 stops and a 40 by 40
grid. It returned 15,220 of 16,000. Each grid models synthetic demand
on operational street data and projected timetables. The workloads
and feeds are private. The shipped example reproduces the method.

For construction costs see the [import measurements](#import-results-on-three-extracts).

These results cover point matrices at a single percentile. Detailed
journeys, other dates and different service policies need independent
[accuracy checks](accuracy.md). The size of one graph says little about
build memory or how much reuse another workload will allow.

## Historical measurements of the first prototype

The initial import included a São Paulo sample. Current tests use
a generated headway feed. The figures below describe the initial build.

On 27 December 2026, macOS arm64, ten logical CPUs, 24 GiB, Rust
1.97.1, release profile, one query thread. Each row represents one
process. The first pass includes launch and network load. The median
uses five warm passes. CPU and maximum resident set size (RSS) cover the
entire child process across six passes. Wall time includes input, response
drain and parsing. CPU excludes the client. Graph construction is separate.

| Fixture | Requests per pass | Graph bytes | First pass ms | Warm median ms | Total CPU ms | Peak RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Synthetic transfer | 3 | 17,256 | 23.07 | 1.82 | 14.35 | 3.83 |
| Bundled São Paulo subset | 2 | 1,357,920 | 16.42 | 3.90 | 24.94 | 8.83 |

The output digest matched across repetitions of each input. These tiny
cases exercise the protocol. They cannot establish city-scale efficiency
or routing parity. Other host activity and filesystem caches were
uncontrolled. CPU time does not measure electrical energy.

## Before replacing a reference engine

See the [direct reference comparisons](reference-checks.md) and
[open adoption checks](../ROADMAP.md#conditions-for-adoption).

1. Record OS, CPU allocation, memory limit, versions, input hashes, feed
   order, calendar coverage and seeds. Use public or synthetic test data
   here. Keep private datasets and application replay outside this repository.
2. Run reference and candidate on the same origin and destination order,
   dates, time zone, access limits, walking speed, transfers, horizon,
   rounding, frequency assumptions and thread counts. Alternate run order.
   Compare **every** cell keyed by departure, origin and destination,
   including missing pairs. Vary thread count and origin chunk size.
3. Test forward and reverse journeys at the boundary, one second earlier
   and one second later. Audit walking access, disconnected streets,
   overnight service, transfer rules, stop and trip identities, arrival
   deadlines, unavailable shapes and uncertain schedules. Distinguish
   an unsupported query from a missing route. Replay entire days in the
   consuming application.
4. Isolate build, cold load, warm throughput and steady state. Compare
   end-to-end p50 and p95, CPU seconds per successful workload, memory
   peak, idle memory, disk, minor and major faults, swap and error counts.
   On Linux use an isolated cgroup for combined peak memory, including
   helpers. Test at least three contrasting networks with one and four
   clients and at least one multi-feed input. Never trade missing results
   for throughput.
5. The proposed adoption target is at least 50% lower CPU and peak RAM on
   equivalent work without worse p95, unexplained coverage losses or
   invalid accepted schedules. It is an engineering target. No production
   claim has been established.

## Service and fleet

On macOS arm64 with Rust 1.97.1, a native release driver loaded one
saved graph per process and evaluated the full day six times. Four
pairs of processes alternated execution order. Each graph was built
from the same streets and projected schedules using its own loader.
The comparison uses the [source kernel revision](../THIRD_PARTY.md)
and the new service calls. Warm time is the median of process medians
over calls two to six. Process CPU, elapsed time and peak resident
memory include graph loading, the first query, all repetitions and an
in-process check of the results. They exclude graph construction.

| Study and departures | Implementation | Warm ms | CPU s | Wall s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| Service · 17,828 | Source | 20.59 | 0.272 | 0.276 | 957 |
| Service · 17,828 | Viafold | 0.58 | 0.048 | 0.050 | 82 |
| Fleet · 17,828 | Source | 3.20 | 0.170 | 0.177 | 972 |
| Fleet · 17,828 | Viafold | 2.08 | 0.039 | 0.041 | 84 |
| Service · 1,184,452 | Source | 835.93 | 5.461 | 5.507 | 2,365 |
| Service · 1,184,452 | Viafold | 3.92 | 0.896 | 0.901 | 322 |
| Fleet · 1,184,452 | Source | 207.85 | 1.928 | 1.938 | 2,522 |
| Fleet · 1,184,452 | Viafold | 171.22 | 1.151 | 1.155 | 319 |

The service comparison checks counts, endpoint clocks, largest gaps,
running-time quantiles and total running seconds per line and direction.
The fleet comparison checks every sampled count on each line and the
network. Peak concurrency agreed at 819 and 73,941. Viafold streams the
individual runs to a sink, while the source retains them. These are
measurements for a consumer that needs summaries. Retaining every run
or serializing it changes memory and CPU costs. The first call may have
to cut all active shapes. The [length cache](../ARCHITECTURE.md#service-planning)
explains most of the difference from later calls.

The larger raw input had two active one-call records with 1,560 seconds
of dwell. The matched copy removed one-call records before building both
graphs. On that copy, the source assigned 110,154 vehicles and Viafold
assigned 110,062. Counting separate line totals explains 88 of the
difference. Replaying simultaneous departures with instantaneous trips
first explains the remaining four. Those choices and the projected
headways are planning assumptions. These counts cannot validate the
number of vehicles an operator actually owns.

For a reproducible small case, run `cargo run --locked --example service`
and `cargo test --locked --test supply`. The [guide](service.md) explains
the inputs and the [dense test](../tests/supply.rs) checks every one of
172,800 departures and the first exact peak.

## Compare shape distances

The [native driver](../examples/measure_shapes.rs) reads the pattern
table, extracts line geometry and requests the first daily service
summary on the same loaded graph. For the [fixture above](#measuring-cost-and-accuracy-together),
use the following command.

```sh
cargo run --release --locked --example measure_shapes -- "$D/transfer.viafold" 20260715
```

Use the same driver, toolchain, build profile and graph file on both
revisions. Check the digest, calls, lines, points and group counts
before looking at the times. The digest covers the binary64 pattern
distances, route vertices, mean distance, speed and vehicle-km.
It cannot establish agreement with a separate router.

A native release harness using the same operations on macOS arm64 with
Rust 1.97.1 compared the kernel at `40a31ed` with the [index](../ARCHITECTURE.md#shape-distances).
Each row is a median across five fresh processes, alternating order by
pair. Pattern and service times exclude loading and hashing. CPU, wall
time and peak RSS include loading, all three calls and the digest.
The graphs were unchanged, at 50, 168 and 216 MiB on disk.

| Stop calls | Kernel | Patterns ms | First service ms | CPU s | Wall s | Peak MiB |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 7,378 | Baseline | 24.58 | 20.22 | 0.075 | 0.078 | 83.8 |
| 7,378 | Indexed | 8.64 | 7.29 | 0.046 | 0.048 | 83.9 |
| 75,755 | Baseline | 867.49 | 774.39 | 1.829 | 1.834 | 405.4 |
| 75,755 | Indexed | 310.11 | 269.36 | 0.766 | 0.768 | 391.8 |
| 23,600 | Baseline | 84.72 | — | 0.203 | 0.205 | 352.9 |
| 23,600 | Indexed | 32.47 | — | 0.150 | 0.152 | 352.9 |

All digests matched, including 3,856,473 line vertices. The first
two graphs use projected service with 222 and 1,327 directional groups.
The third graph has no trips on the requested date. Only its static
pattern and line data contribute to the comparison. The index trades
temporary storage for fewer segment comparisons, so peak RSS can rise
on small inputs. Repeated service reports can reuse the existing
[pattern length cache](../ARCHITECTURE.md#service-planning).

## Compare ride traces with full itineraries

One native release driver ran both [trace](advanced.md#trace-sparse-journeys)
and detailed searches on macOS arm64 with Rust 1.97.1. Four process pairs
per graph alternated execution order. Each process loaded the same graph,
ran 60 ordered pairs at 14:00, then asked for the latest departures for
15:30 on that projected service date. Each search used one worker, a
90-minute horizon, up to three rides, a 20-minute walk limit and the
time objective with estimates allowed. Pairs were ordered by destination.

| Graph size on disk | Reader | Depart ms | Arrive by ms | CPU s | Wall s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 50 MiB | Full | 137 | 140 | 0.301 | 0.303 | 86.6 |
| 50 MiB | Traces | 130 | 137 | 0.291 | 0.293 | 82.6 |
| 168 MiB | Full | 518 | 696 | 1.302 | 1.305 | 320.3 |
| 168 MiB | Traces | 380 | 567 | 1.033 | 1.037 | 315.6 |

Times in milliseconds are median native calls for the entire 60-pair
batch. The first call may populate shared caches. Process medians include
graph loading and hashing. Both readers agreed on the 212 found and 28
missing journeys, all door clocks and walking seconds, and all 377 ride
identities, positions, expected waits and stay-seated flags. Only the
full reader constructs street steps and geometry. Both readers share
the search code. This comparison checks extraction and cost.

## Compare passenger assignment

Two native release drivers used the same projected schedules, streets
and 60 weighted pairs per region. The [source implementation](../THIRD_PARTY.md)
used its shortest-path method and one departure minute. Viafold used
[assignment](assignment.md) with one clock at 14:00, expected waits,
a 90-minute trip budget, 20 minutes per walk, at most three boardings
and one worker. Both generated segment, stop, route, pair and trip
breakdowns. Viafold streamed its rows. The comparison reader retained
its tables. We also queried each pair with `route` on the same Viafold
graph and compared the unrounded journey components.

Four pairs of fresh processes alternated execution order on macOS arm64
with Rust 1.97.1. The graphs had been built in separate processes.
The first-call column times the analysis and reading its output, with
the graph loaded. Process CPU, elapsed time and peak resident memory
include loading and the first call. Values are medians. Viafold numbers
refer to the initial implementation using pairwise searches.

| Region | Reader | Graph MiB | First call ms | CPU s | Wall s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| A | Source | 320 | 69 | 0.224 | 0.231 | 983 |
| A | Viafold | 50 | 144 | 0.167 | 0.170 | 84 |
| B | Source | 837 | 306 | 0.721 | 0.789 | 2,333 |
| B | Viafold | 168 | 398 | 0.476 | 0.478 | 317 |

Departure, travel and event policies matter. The assignment and the
detailed Viafold reader agreed on all 120 classifications and on trip
duration, boardings, walking, waiting and riding for all 104 transit
journeys. The source reader found 103 transit journeys. It chose a
walk for one Viafold miss and one Viafold transit trip. For the 103
common transit journeys the median absolute duration gaps were 10 and
8 seconds by region. For 90 journeys the wait, boarding count and ride
duration matched and the entire difference was in the walking component.
The two implementations use different street propagation. Aggregate
loads differed too. The lower process CPU partly reflects graph loading.
The source took less time once the graphs were in memory.

A second control used the detailed reader of the source kernel. On the
same cases, 118 of 120 outcomes and their transit time breakdowns matched
Viafold. For the other two, that reader returned direct walks of 1,876
and 1,278 seconds. Both exceeded the configured 1,200-second limit.
The first pair used identical coordinates with a 939 m projection gap
at each end. In the initial implementation, setting the direct limit
one second below either duration rejected the walk. Setting it to the
full duration admitted it. Increasing the limit to 90 minutes also
changed four other results. The walking limit affects real choices.
The initial reader counted both connectors even for an identical pair.

After changing the identical-endpoint rule, replaying the 120 cases
changed only the first of those two outcomes. It became a direct
journey of zero seconds. All 104 transit outcomes, segment counts and
summed loads stayed the same. The 1,278-second walk was still rejected.
Check the [connector regression](../tests/coincident.rs) for the case
where different points project onto the same spot.

## Compare shared departures

The [assignment test driver](../examples/measure_assignment.rs) loads a graph and
hashes the complete stream, including ordered pair results and individual trip
loads. Use an [assignment request](../examples/assignment.json) without the
wire operation. Supply a third argument to override the record budget.

```sh
cargo build --locked --release --no-default-features --example measure_assignment
target/release/examples/measure_assignment graph.viafold demand.json 40
target/release/examples/measure_assignment graph.viafold demand.json 4096
```

Compare `digest` and `rows` first. For a destination-major square of
40 × 40 points, each group of 40 records covers one destination. The
larger budget makes the whole square available to the planner. Splitting
a call also repeats setup work. Use identical budgets to measure a code
change. The planner uses actual shared origins, deadlines and exits.
The point counts here define test inputs only.

Four pairs of fresh native processes alternated execution order. Each loaded
one network, then assigned 1,600 records ordered by destination at 14:00
with one worker, a 4,096-record budget and the route policy from the
[passenger study](#compare-passenger-assignment). The first two networks
had projected schedules. A third independent static schedule included
indoor station paths. Its 40 points were sampled without replacement
from sorted unique platform coordinates using seed 1729.
The weight at zero-based index `i` was `(i % 7 + 1) / 4`. The baseline was
`92fe083`. The driver read output fields directly. First call includes
that work. Process CPU, elapsed time and peak resident memory also include
graph loading. Values are medians on macOS arm64 with Rust 1.97.1.

| Graph | Strategy | First call ms | CPU s | Wall s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| 50 MiB | Pairwise | 294 | 0.318 | 0.322 | 85.3 |
| 50 MiB | Shared | 110 | 0.136 | 0.138 | 84.8 |
| 168 MiB | Pairwise | 3,427 | 3.502 | 3.513 | 317.4 |
| 168 MiB | Shared | 884 | 0.964 | 0.968 | 319.0 |
| 216 MiB | Pairwise | 729 | 0.826 | 0.831 | 343.4 |
| 216 MiB | Shared | 399 | 0.505 | 0.511 | 344.5 |

The journey components, summary, trip and segment counts and summed loads
matched. A separate run with the digest driver matched every output row
(2,863, 3,582 and 8,361) across the two budgets and across one and three
workers. A 36 × 36 comparison on each network with estimates allowed
and with strict event selection checked 7,776 queries against detailed
itineraries. All 4,137 found journeys matched on clocks and walking seconds.
All 7,092 rides matched on pattern, vehicle ID, stop positions and
expected-wait and stay-seated flags. Both readers use the same timetable.
The detailed control does not distinguish reasons for missing journeys.
[Separate tests](../tests/journey_traces.rs) check strict miss categories.

An earlier experiment repeated every selected transfer through a station.
On the third graph this increased median process CPU to 1.369 s against
0.795 s for its paired baseline. Now only a longer measured transfer
requires a new search, with tighter bounds for the individual destination.
The decision uses the requested exits and their actual paths. Peak
memory can still increase slightly and a group spanning many exits can
require more work than a few tightly pruned pairs.

## Compare search workspace

Repeat the [shared-departure experiment](#compare-shared-departures)
with `limits.threads` set to one and four. This time both versions
use the digest driver at the same 4,096-record budget. All 14,806 ordered
rows matched across the three inputs, both worker counts and all runs.
The baseline was `482c5dd`. Four alternating pairs per configuration
used the same ARM64 macOS host and Rust 1.97.1. The medians include
startup, loading, one assignment and hashing every serialized record.

| Graph MiB | Workers | Peak MiB before | Peak MiB after | CPU s before | CPU s after | Wall s before | Wall s after |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 1 | 84.2 | 84.0 | 0.120 | 0.118 | 0.122 | 0.120 |
| 168 | 1 | 318.6 | 317.8 | 0.972 | 0.934 | 0.975 | 0.937 |
| 216 | 1 | 343.7 | 343.5 | 0.456 | 0.445 | 0.459 | 0.447 |
| 50 | 4 | 90.1 | 89.5 | 0.188 | 0.186 | 0.075 | 0.075 |
| 168 | 4 | 333.2 | 331.3 | 1.218 | 1.160 | 0.411 | 0.397 |
| 216 | 4 | 355.6 | 353.4 | 0.913 | 0.880 | 0.339 | 0.329 |

The shared graph dominates these process peaks. A stop's fixed live
list storage fell from one 24-byte vector header on this host to one
four-byte index per worker. Live lists use links in the labels instead of
a separate allocation at every touched stop. The direct allocation
difference is easier to interpret than a sub-MiB RSS change. Four
workers reduced elapsed time here but used more CPU and memory than one.

A separate release stream with optional features disabled sent 72 route
queries under each of three walking and event policies to both builds.
All 216 reply payloads matched byte for byte, including geometry and
30 misses. In four alternating pairs on the first network, median
process CPU was 1.633 s before and 1.624 s after. Peak RSS changed
from 95.5 to 94.9 MiB. Wall time rose from 1.663 to 1.696 s. This
panel does not establish a latency improvement for individual routes.

## Verify vehicle occupancy

Repeat the [shared-departure workload](#compare-shared-departures)
with `by_trip` enabled. Retain the original run rows. Generate
synthetic capacities from the encountered keys in their first observed
order. Give every second distinct scoped route 4 places, every third
route row with a direction at that index 2 places, and every fifth
distinct scoped trip 1.5 places. Start all three samples at index zero.
Leave the default unset. Small values deliberately create overloads.
None represent the capacity or demand of an actual operator.

For each original run segment, match the rules independently by ID,
using trip before direction before route. Divide only identifiable
runs by known capacities. Regroup these rows by feed, line and direction
and for the whole network. Compare the three counts, overloaded subset
and peak factor. Repeat with `by_trip` disabled, a 511-record budget
and three workers. Removing the trip rows must produce the same result.

| Graph MiB | Original rows | Occupied run segments | Assessed | Missing capacity | Pooled | Line groups |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 2,863 | 696 | 591 | 105 | 0 | 49 |
| 168 | 3,582 | 801 | 47 | 20 | 734 | 104 |
| 216 | 8,361 | 3,632 | 2,591 | 1,041 | 0 | 152 |

An independent Python reader checked the installed CLI's records.
Every assessment, line and network total matched. Removing `occupancy`
and `crowding` reproduced all 14,806 original rows. This checks how a
known load is interpreted. It cannot validate real demand or passenger
behavior under capacity constraints.

## Compare timetable storage

Use release builds without default features from `d96c966` and the
candidate on the same host, here Rust 1.97.1 on macOS ARM64. For an
initial measurement, open `viafold stream GRAPH` and read one `info`
reply. Sample the resident set with `ps -o rss= -p PID` before closing
stdin. Repeat five times per version in alternating order. This reading
includes the process and memory retained by the allocator. It is
distinct from the lifetime maximum or a sum of Rust allocation sizes.

| Graph MiB | Trips | Trips sharing both clocks | Calls with a redundant copy removed | Loaded MiB before | Loaded MiB after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 31,510 | 20,725 | 520,886 | 82.0 | 79.3 |
| 168 | 199,578 | 169,581 | 4,190,031 | 306.0 | 283.3 |
| 216 | 125,811 | 125,735 | 3,276,880 | 337.3 | 321.7 |

For a query comparison, send eight sampled matrix requests through
each process. First use one square grid of 200, 40 or 32 points at
seconds 50,400 twice, then 50,700, 51,000 and 50,917. Use two workers.
Next take up to 28 origins and 35 destinations at 29,835, 29,948 and
30,334, allowing two boardings and 13 walking minutes at 4.4 km/h.
End with two one-worker queries of 5 × 7 and 3 × 11 cells at 52,101 and
52,102 with 4 and 30 walking minutes respectively. The last query
uses 5.1 km/h. Hash every response byte, including terminal counts.
These are private synthetic point sets. Choose positions appropriate
to your own graph. The exact counts below need the original inputs.

| Graph MiB | Cells | Reachable | Peak MiB before → after | Process CPU s before → after | Elapsed s before → after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 203,008 | 168,254 | 94.9 → 90.1 | 0.668 → 0.637 | 0.392 → 0.373 |
| 168 | 11,008 | 10,162 | 327.9 → 299.4 | 1.019 → 1.026 | 0.619 → 0.613 |
| 216 | 7,876 | 7,342 | 372.8 → 355.0 | 2.810 → 2.801 | 2.766 → 2.759 |

Four alternating pairs per graph matched across 221,892 cells including
repeated samples. Process medians cover loading, search and output. CPU
on the second graph increased by 0.7%. Treat small differences as
inconclusive. For the [assignment workload](#compare-search-workspace)
all 14,806 ordered rows matched at one and four workers. With one worker
the median peak fell by 3.0, 23.6 and 17.7 MiB respectively. The separate
216-response itinerary panel also matched. Its median CPU was 1.617 s
before and 1.483 s after, elapsed 1.641 s and 1.531 s and peak RSS
95.5 and 92.4 MiB.

A separate [build comparison](#compare-graph-builds) produced identical
format 7 bytes for each pair of fresh builds. For the middle input, four
additional alternating pairs gave a median 758.9 → 723.3 MiB peak,
7.276 → 7.395 CPU seconds and 7.345 → 7.452 seconds elapsed.

For the three original files, both readers reproduced every byte on
reserialization. The older 216 MiB file predates the [OSM stairs](stations.md#allow-more-time-for-stairs)
classification. Fresh builds with either binary include that marker and
retain the fixed-step class on 5,542 more street segments. Only the
street class array and the metadata section differ from the old copy.

## Compare trip label storage

Use the [same three graphs and host](#compare-timetable-storage) and
build the base at `243f821`. The candidate [shares optional text](../ARCHITECTURE.md#trip-labels)
and borrows checked columns during loading. Sample retained RSS
after `info` in five alternating pairs. In a separate stream per
binary ask for `fleet` with `include_runs` enabled, the corresponding
service date and a 300-second grid on [0, 140400). Hash every output
byte including summary and terminal records. Report medians over four
alternating pairs. Fleet CPU and elapsed seconds cover the entire
process, including graph loading and output to a local reader.

| Graph MiB | Loaded MiB before → after | Runs | Fleet peak MiB before → after | Fleet CPU s before → after | Fleet elapsed s before → after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 79.4 → 76.3 | 17,828 | 80.1 → 77.5 | 0.0302 → 0.0298 | 0.0322 → 0.0311 |
| 168 | 283.3 → 255.5 | 1,184,452 | 289.8 → 261.9 | 0.4956 → 0.5028 | 0.4986 → 0.5057 |
| 216 | 321.5 → 303.1 | 16,681 | 323.0 → 304.3 | 0.1132 → 0.1106 | 0.1147 → 0.1121 |

The complete fleet responses matched. The middle graph uses estimated
headways heavily. Its median CPU increased by 1.5%. On the separate
[assignment workload](#compare-search-workspace) all 14,806 ordered
rows matched at one and four workers. With four workers the median peak
fell by 2.1 to 29.0 MiB. On the largest graph four-worker CPU rose
from 0.857 to 0.872 seconds. The 216 detailed responses also matched,
including missing journeys. Their median peak fell from 92.3 to 90.0 MiB,
CPU from 1.485 to 1.475 seconds and elapsed from 1.511 to 1.496 seconds.

In four alternating pairs of the [sampled matrix panel](#compare-timetable-storage)
all 221,892 cells and terminal records matched. Median peak RSS fell
by 2.3, 16.8 and 18.3 MiB. Process CPU in seconds was 0.642 → 0.639,
1.045 → 1.019 and 2.834 → 2.851 respectively. Treat small changes in
either direction as inconclusive. Files remained the same size and
both readers reproduced every original byte. Fresh builds matched
each other on all three inputs. Actual savings depend on the number
of trips, repetitions and label lengths.

## Compare station transfers at different walking speeds

Use the [same matrix panel](#compare-timetable-storage) as for timetable
storage, with a release build of `08cd6b8` and the [on-demand reader](../ARCHITECTURE.md#station-transfer-rows).
The baseline recalculates all transfer origins that could encounter a
timed station edge when the integer walking speed changes. The candidate
waits until the search asks for each affected row. The street network,
transfer radius, tie order, station costs and files are the same.

For each graph, alternate both binaries four times and compare full
response bytes. The table shows medians over whole processes, including
loading and output. Affected origins are a property of the graph.
The first two inputs act as controls without timed station transfers.

| Graph MiB | Affected / total origins | Cells | CPU s before → after | Elapsed s before → after | Peak MiB before → after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 0 / 2,900 | 203,008 | 0.642 → 0.620 | 0.375 → 0.363 | 88.0 → 87.9 |
| 168 | 0 / 23,213 | 11,008 | 1.047 → 1.043 | 0.629 → 0.622 | 283.9 → 283.7 |
| 216 | 4,692 / 10,320 | 7,876 | 2.828 → 0.915 | 2.787 → 0.866 | 336.8 → 334.4 |

All 221,892 cells matched. The first prototype held a second full
street label array while routing. In three pairs the largest graph's
median peak rose from 336.6 to 348.0 MiB. Using [sparse blocks](../crates/kernel/src/street/walk/labels.rs)
during a transfer search removed that increase. Small differences on
the controls are inconclusive.

A second panel starts a fresh process for eight requests at 4.4, 4.4,
4.4, 2.7, 3.6, 5.1, 4.4 and 4.4 km/h. Set the boarding limits to 1, 3,
3, 3, 2, 4, 1 and 2, with 1, 4, 4, 4, 2, 2, 2 and 1 workers respectively.
Set walking limits to 15, 20, 20, 20, 12, 30, 10 and 11 minutes. Use
2 × 4 points for each one-ride search and 32 × 32 for the others.
Repeat the second query exactly. Use a single departure per request,
at second 28,800 for the repeat pair and 30,000 plus 217 times the
zero-based index for the others.

All 18,480 cells matched across four alternating pairs. On the input
with timed transfers, median CPU fell from 5.407 to 1.821 seconds,
elapsed from 5.353 to 1.711 seconds and peak RSS from 364.1 to 361.7 MiB.
A request can defer work to the next one. The first one-ride query
fell from 1,307 to 7 ms, the first three-ride query rose from 31 to
427 ms and its immediate repeat took 9 ms with either version.
A query constructing reverse transfer bounds may need every row.

Separately, compare every row in reverse stop order with a complete
recalculation at 750, 1,222 and 1,416 mm/s. Across the three inputs
109,299 rows matched in destination order and cost. The [fixture tests](../crates/kernel/src/transit/speed/tests.rs)
also cover cache eviction, calendar exceptions, predictions, cancellation
and competing readers.

## Skip inactive headway periods

Compared `304ef32` with the period index in this change on macOS
arm64 with Rust 1.97.1, ten logical CPUs and 24 GiB. Both used
`--release --no-default-features --features http` on the same saved
format 7 graphs. The index lives in the active search only. No graph
bytes change.

The [native route driver](#compare-native-journeys) checked every
response byte, including geometry, on each of three networks. For
each input, 48 synthetic pairs and a second between 06:00 and
22:00 were sampled with seed 599621. Query each pair in both
directions of time. Two pairs of fresh processes made three passes
each. Timings include startup. The p95 column pools replay requests.

| Input | Graph MiB | Found / 96 | CPU s | Elapsed s | Peak MiB | Replay p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Scheduled | 50.0 | 86 | 0.513 → 0.487 | 0.538 → 0.506 | 86.0 → 85.1 | 3.23 → 3.17 |
| Six feeds with headways | 168.3 | 92 | 3.044 → 2.867 | 3.108 → 2.943 | 269.7 → 269.9 | 21.35 → 18.96 |
| Station paths | 216.0 | 89 | 0.664 → 0.661 | 0.688 → 0.683 | 308.8 → 309.1 | 3.54 → 3.59 |

The [72-request server panel](reference-checks.md#server-costs-on-network-b)
used one serial client and one worker. Rotate the builds and wait
policies over four fresh processes per combination, five passes each.
Warm CPU is the median server CPU for one of the last three passes.
Check the chosen clocks against the baseline separately for each rule.
All passes agreed, including the four misses.

| Wait | Warm CPU s | Warm p50 ms | Warm p95 ms | Peak MiB | Total CPU s | Elapsed s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Half headway | 1.020 → 0.844 | 12.71 → 10.95 | 37.59 → 24.87 | 271.9 → 270.6 | 5.20 → 4.42 | 5.37 → 4.56 |
| Full headway | 0.985 → 0.856 | 11.73 → 10.84 | 32.13 → 26.51 | 269.9 → 271.1 | 5.08 → 4.49 | 5.22 → 4.64 |

Small changes in peak memory and the slightly higher p95 on the
third input warrant a repeat. These are local observations with
one client. A schedule with many overlapping periods can require
the whole scan.

A second rotation compared the default only. Three fresh processes
per build, five passes each, used 1.015 s of warm CPU on `737cdb3`,
0.987 s on `304ef32` and 0.884 s with the index. The earlier 4.5%
increase between the first two builds did not repeat. The index used
less CPU than both in this run.

## Share identical journey inputs

A matrix can reuse the same timetable search for several answers.
First check the [full and compact formats](#compare-compact-journey-rows)
against individual trips. Then keep the graph, walking policy, clock,
service date and snapshot fixed and vary what is shared. These tests
use the same host, graphs A–C and release profile as the compact rows.
All reported times are milliseconds. Peak RSS is in MiB. CPU and
elapsed time cover a fresh child and four passes. First includes
loading. Warm is the median of three further passes. The client
reads and hashes the replies, parsing the terminal record.

### One origin or one destination

Take the first ten distinct origins and destinations of each native
panel in input order. Use service seconds 28,800 and 29,100 with
estimates allowed, one worker, three rides, a two-hour trip limit and
20 minutes per walk. Each direction returns 200 cells per network.
All 1,200 cells matched independent calls, including 179 unreachable
results.

For the comparison build only, retain the shared street grid but
disable [departure grouping](../crates/kernel/src/itinerary/options/clocks/batch.rs)
and [reverse prediction reuse](../crates/kernel/src/itinerary/options/clocks/hints.rs).
Use each pair's bounds and its own reverse prediction. Compare with
the normal search on the same revision. The latter can scan once
per origin and departure or share a reverse bound per destination
and deadline. It still checks selected walks and proves the latest
departure for each pair. A correction can require a separate probe.
The table reports medians of four alternating pairs of processes.

| Pair → shared | CPU | Elapsed | Peak RSS | First | Warm |
| --- | ---: | ---: | ---: | ---: | ---: |
| A departures | 148 → 119 | 150 → 121 | 71.0 → 71.6 | 66.9 → 60.1 | 26.8 → 19.3 |
| A deadlines | 171 → 69 | 173 → 71 | 71.0 → 70.6 | 72.7 → 47.6 | 32.3 → 6.9 |
| B departures | 1,048 → 810 | 1,054 → 816 | 253.2 → 253.6 | 342.9 → 274.2 | 233.1 → 173.9 |
| B deadlines | 2,385 → 416 | 2,389 → 418 | 252.7 → 251.3 | 667.8 → 177.1 | 568.5 → 76.5 |
| C departures | 625 → 579 | 627 → 581 | 269.7 → 269.6 | 236.3 → 228.0 | 126.7 → 114.8 |
| C deadlines | 530 → 285 | 532 → 287 | 269.9 → 269.4 | 213.6 → 153.7 | 103.5 → 41.6 |

The shared searches were already available before the change below.
Warm time fell in all six groups. Departure searches on A and B used
up to 0.6 MiB more at peak. This control isolates the effect of sharing
on a fixed grid. It does not predict the benefit for individual trips.

### Repeated points and service clocks

Compare `b8b792d` with the change that shares [identical matrix
inputs](../src/journey_matrix.rs). Use five alternating pairs of
processes per format. Start with the [504-cell workloads](#compare-compact-journey-rows).
In each request take the first three linked origins and destinations.
For origins use input indices 0, 1, 2, 2, 1, 0. For destinations use
0, 1, 2, the unlinked point, 1, 2, 0. The repeated service seconds
stay in place. The budget of 42 in the second request of each
direction holds two original origins including duplicate cells.
Both formats retained every row, column, estimate flag and missing
reason. The 1,512 cells also matched independent route calls, with
888 times, 408 strict rejections and 216 unreachable results.

| Previous → shared inputs | CPU | Elapsed | Peak RSS | First | Warm |
| --- | ---: | ---: | ---: | ---: | ---: |
| A full | 322 → 236 | 202 → 167 | 78.1 → 74.3 | 71.7 → 62.0 | 41.9 → 33.8 |
| A duration | 320 → 237 | 199 → 167 | 78.9 → 74.5 | 68.2 → 62.9 | 42.1 → 33.8 |
| B full | 3,246 → 1,425 | 2,240 → 993 | 261.3 → 257.3 | 624.5 → 314.2 | 532.4 → 222.3 |
| B duration | 3,203 → 1,438 | 2,203 → 1,001 | 260.8 → 257.4 | 615.3 → 323.0 | 527.1 → 225.6 |
| C full | 614 → 412 | 417 → 315 | 271.4 → 270.5 | 178.9 → 156.4 | 73.0 → 48.9 |
| C duration | 592 → 409 | 403 → 312 | 271.1 → 270.6 | 177.6 → 157.6 | 71.1 → 48.4 |

For a control without duplicate inputs take the first six distinct
points on each axis from the ten-point comparison. Keep the unlinked
column and use three consecutive seconds starting at 28,799 or 30,059.
Repeat the same five pairs with full rows. Every reply remained
byte-identical and all 1,512 cells matched individual trips.

| Distinct inputs | CPU | Elapsed | Peak RSS | First | Warm |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 334 → 336 | 227 → 229 | 74.5 → 74.7 | 76.7 → 76.8 | 49.2 → 49.2 |
| B | 3,991 → 3,990 | 2,626 → 2,636 | 264.6 → 264.4 | 710.7 → 736.5 | 646.0 → 629.2 |
| C | 985 → 987 | 722 → 724 | 271.9 → 271.8 | 257.4 → 258.3 | 151.7 → 152.0 |

With repeats, full matrix CPU fell by 27–56%. Without them, the extra
indexing still runs and all three elapsed medians rose by less than 1%.
First use on B rose by 26 ms. Check the actual repetition rate and
batch size when planning capacity. This optimization has no effect on
an independent `route` call.

## Compare scheduled scans for a deadline

A reverse search needs a latest boarding at each stop for the next
round. It also needs a way to prove which vehicle to take. These are
different requirements. Try the [two-vehicle connection](../tests/journey_matrix.rs)
with the directed station walk and a deadline of 08:40:07.

| Clock | What the passenger can do |
| --- | --- |
| 07:59:45 | Walk 15 s to the feeder. One second later misses it. |
| 08:10:00 | Leave the feeder. Walk 30 s inside the 240 s transfer minimum. |
| 08:15:00 | After a further 60 s margin, catch the first departure. Arrive at 08:30:07. |
| 08:25:00 | Catch the last departure and arrive at 08:40:07. |

Keeping only the last feasible onward vehicle loses ten minutes with
the **same** initial departure. With a 61 s margin only the later
vehicle works. Replay the forward search at the predicted second and
test the second after it. The fixture checks margins 59, 60 and 61 s,
both directions and adjacent arrival limits. See the [refinement
algorithm](../crates/kernel/src/options/deadline.rs).

### Cost of sorting departures

On 29 December 2026 we tested two additional indexes on the same
[three graphs and host](#compare-compact-journey-rows). The experiment
used the scheduled scan from `e698c5f`. Process 48 deadline requests
from each [native panel](#measure-entrance-walks) with one worker, three
rides, 120 minutes, 20 minutes walking at 3.6 km/h, default margins and
estimates disabled. The reverse rounds include checks for journeys
that require estimates. Keep the existing frequency and through
service logic in both paths.

1. Store the departure, vehicle and boarding position for each
   scheduled hop in 12 bytes. Sort all hops by that tuple. Use a
   directory from vehicle to pattern and trip. Scan the time window
   backwards, skipping unmarked patterns. A vehicle becomes usable
   at an eligible downstream exit. At equal departure times visit
   downstream positions of the same vehicle first.
2. Instead sort each pattern separately. Restrict its time window
   to the latest possible exit and visit only marked patterns.
3. Compare each boarding clock in the window with the existing
   pattern pass before timing. Run the two passes in alternating
   order four times each per round. Sum mean round times over the
   48 requests. Report the median of five fresh processes. Keep
   index construction outside the scan timer.

| Graph | Hops | Index | Extra MiB | Build ms | Existing → trial scan ms |
| --- | ---: | --- | ---: | ---: | ---: |
| A | 403,375 | Global | 4.89 | 9.80 | 4.98 → 20.21 |
| B | 1,076,786 | Global | 13.01 | 28.44 | 23.06 → 43.76 |
| C | 429,448 | Global | 5.17 | 12.14 | 7.53 → 17.03 |
| A | 403,375 | Per pattern | 4.62 | 4.40 | 4.88 → 8.80 |
| B | 1,076,786 | Per pattern | 12.35 | 10.82 | 23.03 → 16.92 |
| C | 429,448 | Per pattern | 4.93 | 5.66 | 7.38 → 8.78 |

Extra memory counts index capacities only. These are elapsed times
inside an instrumented process. Only B benefited from a per-pattern
index. Neither index ships. Bounding the [existing vehicle pass](../crates/kernel/src/options/search/reverse.rs)
by reachable exits took 4.25, 19.66 and 7.10 ms compared with 4.40,
23.19 and 7.17 ms in a separate paired run with six passes per round.
This needs no second copy of the schedules. An [independent enumeration](../crates/kernel/src/options/search/reverse/tests.rs)
checks legal boarding and exit pairs with overtaking, repeated stops,
conditional events and signed clocks.

### Cost of the complete journey

Compare `fa303bd` with the exit limits on the [native requests](#compare-native-journeys).
Split each panel by direction. Each row uses 48 requests, five fresh
pairs of processes and three passes. Allow estimates and use zero
boarding and transfer margins. Include graph loading, walking, forward
proofs, geometry, serialization and shutdown in CPU and elapsed time.
First includes loading. Pool the two warm passes. The graph files
are unchanged. All replies matched byte for byte.

| Panel | CPU s | Wall s | Peak MiB | First ms | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A deadline | 0.285 → 0.288 | 0.297 → 0.304 | 75.1 → 75.2 | 34.6 → 34.3 | 0.974 → 0.983 | 3.401 → 3.310 |
| A departure | 0.346 → 0.347 | 0.359 → 0.360 | 75.7 → 75.8 | 35.1 → 34.8 | 1.520 → 1.530 | 3.750 → 3.688 |
| B deadline | 1.143 → 1.139 | 1.180 → 1.175 | 254.9 → 254.9 | 115.6 → 116.4 | 7.522 → 7.309 | 9.589 → 9.199 |
| B departure | 1.252 → 1.244 | 1.289 → 1.280 | 256.3 → 256.3 | 116.9 → 118.0 | 7.789 → 7.656 | 10.442 → 10.864 |
| C deadline | 0.344 → 0.348 | 0.361 → 0.362 | 270.9 → 271.0 | 126.8 → 122.7 | 0.878 → 0.993 | 2.631 → 3.137 |
| C departure | 0.415 → 0.419 | 0.430 → 0.435 | 271.3 → 271.2 | 123.9 → 125.1 | 0.846 → 0.844 | 3.793 → 3.866 |

The forward-only rows are controls. The largest apparent regression
was the deadline p95 on C. We checked it two more ways.

- Nine more process pairs with five passes gave 0.794 → 0.760 CPU s,
  0.847 → 0.806 elapsed s, 273.0 → 272.1 MiB peak and 4.64 → 4.36 ms
  warm p95.
- Alternating the two resident processes on each request gave
  5.45 → 5.41 ms for the median of nine warm p95s, five warm passes
  each. This changes process scheduling and memory pressure.

The reversal and the change in absolute times make a general latency
claim unsafe. In [one-destination batches](#one-origin-or-one-destination)
the median warm pass over 200 cells changed from 8.93 → 8.75 ms,
96.15 → 93.86 ms and 49.97 → 51.62 ms on A, B and C respectively.
Keep measuring the complete workload alongside the inner loop.

## Share deadline predictions

An arrival matrix can reuse the latest possible boarding at each stop
when several origins share a destination and service window. The
[worker](../crates/kernel/src/itinerary/options/clocks/hints.rs)
computes a fresh access time, direct path and forward proof for every
pair. See the [clock tests](../tests/journey_matrix.rs) for mixed
service types, duplicate windows, separate chunks and workers.

Compared `5b2ce41` with this change in release mode with HTTP enabled
and other optional features disabled. Both processes read the same
saved graph. Used macOS arm64, ten logical CPUs, 24 GiB and Rust 1.97.1.
Each process used two workers, three alternating process pairs per
input. Each of five requests used a 20 × 20 grid sampled with seed
599621. Arrival seconds were 30,200, 53,011, 30,400, 30,200 and the
list [29,899, 30,200, 29,899]. The third request required strict event
times. All other requests allowed estimates. Used a 20-minute walk
at 3.6 km/h, three rides, a two-hour budget and zero boarding margins.
All 8,400 cells matched byte for byte, including misses and evidence.

| Input | Graph MiB | Found / 2,800 | CPU s | Elapsed s | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scheduled | 50.0 | 2,037 | 1.273 → 0.819 | 0.659 → 0.429 | 81.7 → 83.0 |
| Six feeds with headways | 168.3 | 2,556 | 12.473 → 12.386 | 6.350 → 6.302 | 273.0 → 271.4 |
| Station paths | 216.0 | 2,418 | 5.893 → 5.844 | 3.020 → 3.000 | 309.5 → 309.4 |

CPU and peak memory are child process medians. Elapsed time includes
startup and pipes. Only the scheduled panel showed a substantial CPU
reduction. Its median peak rose by 1.3 MiB. The other inputs still
spent most of their time in forward searches and transfer walks.

## Reuse walks across matrix cells

Compare `5604339` with the [shared walks](../crates/kernel/src/itinerary/options/clocks/grid.rs)
on the [same five requests](#share-deadline-predictions), once as
departures and once as deadlines. The first request had no saved
walks. Each fresh process used one direction and one worker count.
Three process pairs alternated order on macOS arm64 with Rust 1.97.1,
ten logical CPUs and 24 GiB. Both release builds enabled only HTTP
among optional features. Elapsed time includes the client, graph load,
all replies and exit. CPU and peak RSS are child process medians.

Each direction on the scheduled graph used 32 × 32 points with
7,168 cells, of which 5,915 had a trip. Each direction on the other
two graphs used 14 × 14 points with 1,372 cells. Headways gave 1,237
trips in each direction. Station paths gave 1,198 for departure and
1,195 for arrival. All 34,160 cells across the configurations matched
the original bytes, including every failure status and tie.

| Graph MiB | Clock | Workers | CPU s | Elapsed s | Peak MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| Scheduled 50.0 | Depart | 1 | 0.658 → 0.323 | 0.662 → 0.326 | 82.0 → 80.3 |
| Scheduled 50.0 | Arrive | 1 | 1.197 → 0.756 | 1.201 → 0.759 | 80.9 → 80.3 |
| Scheduled 50.0 | Depart | 4 | 1.169 → 0.418 | 0.335 → 0.148 | 92.3 → 87.3 |
| Scheduled 50.0 | Arrive | 4 | 3.084 → 0.900 | 0.813 → 0.277 | 90.5 → 84.5 |
| Headways 168.3 | Depart | 2 | 1.404 → 1.294 | 0.773 → 0.718 | 276.7 → 277.1 |
| Headways 168.3 | Arrive | 2 | 6.379 → 5.824 | 3.255 → 3.029 | 271.1 → 269.9 |
| Station paths 216.0 | Depart | 2 | 0.890 → 0.732 | 0.514 → 0.436 | 308.1 → 308.0 |
| Station paths 216.0 | Arrive | 2 | 2.680 → 2.451 | 1.397 → 1.318 | 308.5 → 307.8 |

A separate run shared walks within each request only. With four
workers on the scheduled input it used 0.563 s of CPU for departures
and 1.070 s for deadlines. The single retained set helps when the
points recur. Distinct layouts can evict each other. In-flight readers
can keep older sets alive. One headway run showed a small peak increase.
See the [privacy implications](../SECURITY.md) before sharing a process.

## Discard connections that miss a deadline

Compare the boarding and alighting [time limits](accuracy.md#verify-the-last-departure)
with `c567166`. Repeated the arrival half of the [walking comparison](#reuse-walks-across-matrix-cells)
on the same graphs, clocks, sample, worker counts and host with Rust
1.97.1. Each graph used three alternating pairs of fresh processes.
Both release builds enabled only HTTP among optional features. Elapsed
time includes startup and the client. CPU and peak RSS are child
process medians. All 17,080 cells matched byte for byte.

| Graph MiB | Workers | CPU s | Elapsed s | Peak MiB |
| --- | ---: | ---: | ---: | ---: |
| Scheduled 50.0 | 1 | 0.750 → 0.191 | 0.753 → 0.194 | 80.1 → 79.7 |
| Scheduled 50.0 | 4 | 0.856 → 0.218 | 0.262 → 0.093 | 84.1 → 82.7 |
| Headways 168.3 | 2 | 5.400 → 5.565 | 2.840 → 2.902 | 270.1 → 270.2 |
| Station paths 216.0 | 2 | 2.300 → 2.333 | 1.242 → 1.257 | 307.6 → 308.3 |

On the scheduled input, the first 32 × 32 request with one worker
took 160.0 ms before and 70.9 ms after. The second took 106.0 and
19.3 ms. Retaining the static distance bounds as well gave 0.300 s
of process CPU on that input in a separate run. The two other
panels spent slightly more CPU and memory. A timetable that lacks
a complete reverse scan still needs forward refinement.

A separate check sent 96 individual journeys per graph, with two
process pairs and three passes. The complete replies matched on all
288 requests, including 21 misses. The detailed search does not use
the matrix time limits.

## Predict deadlines on frequency service

Repeat the [deadline comparison](#discard-connections-that-miss-a-deadline)
against `2ec0e2c`, using the same host, graphs, workload and release
flags. Four pairs of fresh processes alternated order on each panel.
The last panel repeats the headway input with equal-stop interpolation
and a passenger margin after the published minimum. The five requests
use first and transfer margins of (0, 120), (47, 0), (19, 10), (30, 0)
and (0, 120) seconds. Use half waits on the first two, full waits on
the rest. Request three still requires published clocks.

| Input MiB | Workers | Trips / cells | CPU s | Elapsed s | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scheduled 50.0 | 1 | 5,915 / 7,168 | 0.181 → 0.180 | 0.183 → 0.182 | 79.8 → 79.6 |
| Scheduled 50.0 | 4 | 5,915 / 7,168 | 0.200 → 0.199 | 0.083 → 0.084 | 82.6 → 82.4 |
| Headways 168.3 | 2 | 1,237 / 1,372 | 5.681 → 0.568 | 2.952 → 0.341 | 270.1 → 269.3 |
| Station paths 216.0 | 2 | 1,195 / 1,372 | 2.341 → 2.321 | 1.257 → 1.247 | 308.4 → 308.0 |
| Headways, varied margins 168.3 | 2 | 1,236 / 1,372 | 7.596 → 0.611 | 3.975 → 0.366 | 270.9 → 269.5 |

All 18,452 cells matched byte for byte, including misses, clocks,
walking times and boarding counts. The [inverse clock](accuracy.md#invert-a-frequency-period)
lets many origins share one reverse pass. Only the frequency panels
show a large effect. The first 14 × 14 request with zero margins
took 429.4 → 50.0 ms and the second 468.6 → 42.8 ms.

Also ran three passes of the [96 single journeys](#compare-native-journeys)
per graph in four process pairs. All replies matched, including
21 misses. A single journey can use a prediction but cannot share it.

| Input | CPU s | Elapsed s | Peak MiB | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scheduled | 0.463 → 0.463 | 0.481 → 0.482 | 85.2 → 85.3 | 0.90 → 0.91 | 3.03 → 3.05 |
| Headways | 2.708 → 2.483 | 2.766 → 2.539 | 269.6 → 269.3 | 7.60 → 7.87 | 18.32 → 12.36 |
| Station paths | 0.662 → 0.663 | 0.685 → 0.686 | 308.8 → 309.5 | 1.61 → 1.61 | 3.71 → 3.61 |

The median headway request took longer even as its p95 fell.
Peak RSS on the station input rose by 0.7 MiB. Both measurements
include separate street searches. Neither establishes improvement
for every request or host.

## Follow through services backwards

Compare the [dated continuation scan](../crates/kernel/src/options/search/reverse/through.rs)
with `e3ff081` on the [same five requests](#share-deadline-predictions)
and [grid sizes](#discard-connections-that-miss-a-deadline).
Six pairs of release processes alternated order on the same macOS
arm64 host with Rust 1.97.1 and only HTTP among optional features.
Each pair used the same saved graph, clocks and worker counts.
All 17,080 cells matched, including missing trips and boarding counts.

| Input MiB | Workers | Trips / cells | CPU s | Elapsed s | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scheduled 50.0 | 1 | 5,915 / 7,168 | 0.186 → 0.184 | 0.188 → 0.187 | 79.6 → 79.5 |
| Scheduled 50.0 | 4 | 5,915 / 7,168 | 0.205 → 0.203 | 0.086 → 0.086 | 82.9 → 82.4 |
| Headways 168.3 | 2 | 1,237 / 1,372 | 0.612 → 0.603 | 0.366 → 0.361 | 269.4 → 269.2 |
| Station paths 216.0 | 2 | 1,195 / 1,372 | 2.495 → 0.613 | 1.341 → 0.383 | 308.0 → 308.7 |

The station input has 6,974 declared through links before date
filtering. Its first request took 196.0 → 51.3 ms and the second
196.8 → 48.9 ms. Skipping two zero-filled arrays avoids allocating
24 bytes per stop per worker on eligible batches. The process still
used 0.7 MiB more at peak on this graph. The active service can keep
one incoming edge index and the workers retain deadline rows.

For [single journeys](#compare-native-journeys), ran four fresh pairs
per graph, three passes per pair. All 288 replies matched, including
21 misses. CPU, elapsed time and peak RSS are process medians.
Elapsed time includes load and communication with the client.

| Input | CPU s | Elapsed s | Peak MiB | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scheduled | 0.497 → 0.510 | 0.518 → 0.534 | 85.0 → 85.3 | 0.99 → 0.98 | 3.24 → 3.28 |
| Headways | 2.507 → 2.556 | 2.566 → 2.615 | 269.6 → 269.5 | 8.25 → 8.05 | 13.26 → 12.65 |
| Station paths | 0.658 → 0.555 | 0.680 → 0.577 | 308.9 → 308.9 | 1.63 → 0.95 | 3.70 → 3.22 |

Single-journey CPU rose by 2.6% and 2.0% on the two inputs without
through links. The strongest improvement here is specific to a
workload where a continuation previously disabled the reverse scan.

## Reuse the last verified journey

Compare `ee5a5ca` with the [deadline search](../crates/kernel/src/options/deadline.rs)
and [path extraction](../crates/kernel/src/itinerary/options.rs) in
release mode with HTTP enabled and other optional features disabled.
The measurements use the [same saved graphs](#follow-through-services-backwards),
macOS arm64 with ten logical CPUs, 24 GiB and Rust 1.97.1. Ran six
pairs of fresh processes, alternating order, with three passes of the
[96 single journeys](#compare-native-journeys) per graph. CPU and peak
RSS are child process medians. Elapsed time includes startup, graph
load and the client. Warm percentiles exclude the first pass.

| Input MiB | Trips / 96 | CPU s | Elapsed s | Peak MiB | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Scheduled 50.0 | 86 | 0.480 → 0.448 | 0.500 → 0.467 | 85.2 → 85.3 | 0.96 → 0.78 | 3.24 → 3.04 |
| Headways 168.3 | 92 | 2.640 → 2.111 | 2.706 → 2.173 | 270.0 → 269.6 | 8.54 → 6.97 | 13.77 → 9.29 |
| Station paths 216.0 | 89 | 0.623 → 0.593 | 0.650 → 0.619 | 309.5 → 309.4 | 1.04 → 1.01 | 3.79 → 3.67 |

All 288 complete replies matched, including geometries, estimates and
failed searches. The largest CPU reduction was 20% on the headway input.
The median first reply there took 97.2 → 98.1 ms. Memory moved by less
than 0.4 MiB on each single-journey panel.

Separately, three alternating pairs repeated the [deadline matrices](#discard-connections-that-miss-a-deadline).
All 17,080 cells matched. Scheduled CPU with four workers increased
from 0.212 to 0.220 s and peak RSS from 82.8 to 84.0 MiB. With one
worker the CPU median stayed at 0.181 s. Headway CPU was 0.629 →
0.631 s and station CPU was 0.689 → 0.641 s. A matrix cell returns
clocks without drawing a route. It does not need the final geometry
pass that this change avoids on an exact prediction.

## Alternate station clocks

Compare `d383869` with [shared transfer bounds](../ARCHITECTURE.md#station-transfer-rows)
on the 216.0 MiB format 8 graph with mapped stations. Use the same
host and release flags as the [journey comparison](#reuse-the-last-verified-journey).
Sample 12 of its 96 requests without replacement using Python 3.13
`random.Random(6703).sample`. Keep the date, locations, times and
directions. Allow estimates, three rides, a 20-minute walk and a
120-minute trip. Use one worker, intersection delays, equal-stop
interpolation, zero boarding slack, 120 seconds after the transfer
minimum and 120 seconds for subway access.

- **Alternating** repeats the following sequence twice, in km/h.
  3.6 `otp`, 4.5 `walk_speed`, 4.5 `per_step`, 5.4 `otp`,
  3.6 `walk_speed`, 5.4 `per_step`.
- **Fixed** uses 4.5 `walk_speed` throughout.
- **Stored** uses the graph's reference rate of 3.6 `per_step`.

Run three fresh process pairs per sequence, reversing order on the
second pair. Read `info` before the first route. CPU, elapsed time
and peak RSS include startup and loading. All values are medians
across the three processes per build. Compute each process's p50
and nearest-rank p95 on requests 2–12. With eleven observations the
p95 is the slowest of them. These requests can still fill cold rows.

| Policy | CPU s | Elapsed s | Peak MiB | Load ms | First ms | Next p50 ms | Next p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Alternating | 15.474 → 1.158 | 15.506 → 1.161 | 311.8 → 312.3 | 95 → 97 | 1,283 → 318 | 1,285 → 84.4 | 1,384 → 140.0 |
| Fixed | 1.390 → 0.695 | 1.393 → 0.698 | 308.6 → 309.6 | 94 → 95 | 1,223 → 321 | 6.03 → 20.10 | 10.10 → 76.42 |
| Stored | 0.159 → 0.156 | 0.162 → 0.159 | 307.8 → 307.0 | 96 → 96 | 9.78 → 9.58 | 4.61 → 4.58 | 6.12 → 5.83 |

All response bytes matched, including one miss in each sequence.
Switching clocks previously repriced every affected row. With the
shared bounds, the forward search prices the rows it visits. At a
fixed rate, part of the first request's work moves to later requests.

To separate cold rows from repeated lookups, run four passes of
the **fixed** sequence in three more alternating pairs. All four
passes returned the same bytes. In passes 2–4 the median p50 was
2.27 → 2.30 ms and p95 was 7.30 → 7.22 ms. Across all four passes
CPU was 1.500 → 0.799 s, elapsed time 1.508 → 0.805 s and peak RSS
309.3 → 310.0 MiB. Check the mix of new and repeated locations for
each deployment. The small warm differences are inconclusive.

## Measure entrance walks

Use the [same host and build flags](#reuse-the-last-verified-journey).
Compare `fdb4294` with the [entrance search](../crates/kernel/src/itinerary/options/endpoints/entrances.rs)
on the three saved graphs, leaving the new option disabled. Run three
alternating [process pairs](#compare-native-journeys) of three passes
per graph. All 2,592 response pairs matched byte for byte. CPU and
elapsed time include load. Warm p95 excludes the first pass.

| Graph MiB | CPU s | Elapsed s | Peak MiB | First reply ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A 50.0 | 0.437 → 0.442 | 0.455 → 0.460 | 85.3 → 85.2 | 27.9 → 28.1 | 3.10 → 2.97 |
| B 168.3 | 1.890 → 1.949 | 1.952 → 2.006 | 268.5 → 268.5 | 95.4 → 95.2 | 8.27 → 8.58 |
| C 216.0 | 0.492 → 0.501 | 0.514 → 0.523 | 308.3 → 308.0 | 99.1 → 100.0 | 3.06 → 3.11 |

CPU rose by 1–3% in this small run. Repeat with more process pairs
before assigning a cause. The graph format and file sizes stayed fixed.

For the opt-in policy, use the [12 sampled requests](#alternate-station-clocks)
on C at 3.6 km/h with the `otp` clock. Run [the HTTP driver](#compare-one-client-with-four)
with one serial pass and four measured passes per server, three
fresh servers per configuration. The table gives process medians.
CPU and peak RSS include launch and the initial serial pass. Each
policy had identical replies across clients, repetitions and passes.
The [policies intentionally differ](reference-checks.md#compare-exact-entrances).

| Clients | Exact entrances | CPU s | Peak MiB | Launch ms | Serial pass ms | Warm elapsed s | Warm p95 ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | Off | 0.821 | 310.2 | 99.7 | 631.7 | 0.108 | 6.31 |
| 1 | On | 0.818 | 310.1 | 96.8 | 627.0 | 0.108 | 6.20 |
| 4 | Off | 0.847 | 315.2 | 95.0 | 627.6 | 0.042 | 7.05 |
| 4 | On | 0.850 | 315.1 | 94.9 | 628.3 | 0.042 | 7.16 |

## Skip impossible transfers

Compare `d81236b` with the [forward transfer check](../ARCHITECTURE.md#station-transfer-rows)
using the same [release build and host](#reuse-the-last-verified-journey).
Repeat the [12 station requests](#alternate-station-clocks) on the
216.0 MiB graph with `frequency_wait=full_headway`. The entrance row
uses 3.6 km/h, `otp` and `exact_entrances=true`. Alternate execution
order over five process pairs per policy. Read `info` to time loading
separately. Report process medians, including startup in CPU and
elapsed time. The p95 of the next eleven requests is their maximum.

| Policy | CPU s | Elapsed s | Peak MiB | Load ms | First ms | Next p50 ms | Next p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fixed | 0.693 → 0.624 | 0.696 → 0.627 | 309.7 → 309.5 | 91.9 → 92.3 | 320 → 319 | 20.3 → 13.9 | 77.3 → 49.8 |
| Alternating | 1.145 → 0.932 | 1.149 → 0.935 | 312.0 → 312.0 | 91.4 → 92.5 | 320 → 319 | 83.2 → 49.7 | 138.0 → 124.5 |
| Stored | 0.148 → 0.147 | 0.150 → 0.150 | 306.9 → 307.0 | 89.8 → 89.0 | 9.0 → 9.2 | 4.50 → 4.56 | 5.86 → 5.90 |
| Entrances | 0.689 → 0.640 | 0.692 → 0.643 | 309.1 → 309.1 | 89.5 → 88.7 | 318 → 320 | 17.5 → 12.6 | 73.1 → 79.1 |

All 240 response pairs matched. The first request at an alternate
speed still builds lower bounds. CPU fell by 10% at a fixed speed
and 19% with alternating profiles. The slowest subsequent entrance
request grew by 6 ms. On this 10,045-stop graph the stop directory
payload fell from 80,360 bytes per alternate speed on a 64-bit host
to 2,512 bytes shared by all speeds. Process peaks changed little.

Repeat the fixed and alternating sequences [over HTTP](#compare-one-client-with-four).
Use three fresh servers for each build, policy and client count.
Reverse build order for the middle pair. Each server runs one serial
pass and four measured passes. CPU and peak RSS include launch and
the serial pass. The last two columns cover the 48 subsequent calls.

| Policy | Clients | CPU s | Peak MiB | Launch ms | Serial ms | Warm elapsed s | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fixed | 1 | 0.811 → 0.738 | 310.7 → 310.7 | 90 → 90 | 604 → 531 | 0.126 → 0.128 | 7.15 → 7.25 |
| Fixed | 4 | 0.875 → 0.811 | 320.6 → 321.1 | 91 → 91 | 601 → 535 | 0.054 → 0.055 | 10.15 → 9.96 |
| Alternating | 1 | 3.994 → 2.931 | 313.1 → 313.2 | 91 → 90 | 1,055 → 842 | 2.867 → 2.015 | 137 → 123 |
| Alternating | 4 | 3.280 → 2.531 | 325.7 → 332.8 | 90 → 90 | 1,054 → 840 | 1.577 → 1.054 | 414 → 246 |

Every server returned the same bytes for the same requests. With
four clients alternating profiles, CPU fell 23% while peak RSS rose
7.1 MiB. The smaller directory alone cannot predict concurrent
memory use. The [standard three-network panel](#measure-entrance-walks)
also matched all 2,592 replies across three process pairs per graph.
On that panel CPU changed by less than 1% on each graph.

## Compact street geometry

Compare `285432d` with the [compact street columns](../ARCHITECTURE.md#street-geometry-in-memory)
using the same [release flags and machine](#reuse-the-last-verified-journey).
The graph on disk is unchanged. For a load-only measurement, use the
`D` directory and graph from the [first example](#measuring-cost-and-accuracy-together).

```sh
printf '%s\n' '{"op":"info"}' > "$D/info.ndjson"
uv run --no-project --python 3.13 python -IB scripts/measure.py \
  "$D/transfer.viafold" "$D/info.ndjson" --repeats 0
```

With no replays the median warm time is null. The first reply includes
the launch, graph load and inventory. Child CPU and peak RSS include
shutdown. To compare two releases, alternate their order on the same
file. Use one fresh process per sample and compare the inventory bytes.
The local driver also timed shutdown with a monotonic clock.

Nine process pairs per graph gave these medians. A has a schedule,
B includes headways and multiple feeds, and C has mapped station paths.

| Input MiB | First reply ms | Elapsed ms | CPU ms | Peak MiB |
| --- | ---: | ---: | ---: | ---: |
| A 50.0 | 23.7 → 24.6 | 25.6 → 26.7 | 23.8 → 24.7 | 76.5 → 68.5 |
| B 168.3 | 79.4 → 81.1 | 90.1 → 91.8 | 87.2 → 89.8 | 256.0 → 243.4 |
| C 216.0 | 96.7 → 102.0 | 105.9 → 110.8 | 103.9 → 108.8 | 303.5 → 266.1 |

The largest file contains 2,245,467 street pairs and 6,604,404
intermediate points. Shorter way IDs and ranges accounted for about
17 MiB of the reduction. Shared coordinate prefixes saved a further
20 MiB. A prototype that first expanded all points before encoding
them increased the peak on B. Reusing the latitude buffer avoided
that extra allocation. Opening the largest file still took 5 ms longer.

The [three-network journey panel](#measure-entrance-walks) used 96
requests per network and three passes per process. All 10,368 replies
across five process pairs and an independent seven-pair repeat matched
byte for byte. Peak RSS fell by 8–37 MiB in both runs. The five-pair
run had the following medians.

| Graph | CPU s | Elapsed s | Peak MiB | Launch and first reply ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 0.486 → 0.496 | 0.508 → 0.519 | 85.5 → 77.7 | 29.6 → 30.8 | 3.36 → 3.27 |
| B | 2.202 → 2.212 | 2.282 → 2.288 | 270.0 → 257.7 | 102.4 → 103.8 | 14.68 → 17.18 |
| C | 1.076 → 1.016 | 1.142 → 1.077 | 311.2 → 275.6 | 148.2 → 199.4 | 6.79 → 6.19 |

The p95 increase on B reversed in the repeat (35.56 → 31.81 ms).
Baseline CPU on B more than doubled between runs. This panel supports
the reduction in memory. It cannot establish a latency improvement.

For the [native matrix comparison](#compare-native-routers), alternate
three pairs of processes per strategy and graph. Compare the full result
digest of every single-clock and batch run in both builds. A used 200
points and ten clocks, B used 40 points and ten clocks, and C used 40
points and one clock. The worker counts were two, two and one. All
417,600 cells matched, including unreachable pairs. The table shows
medians for the batch strategy. A single clock has no warm pass.

| Graph | CPU s | Elapsed s | Peak MiB | Load ms | First clock ms | Later p50 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1.225 → 1.227 | 0.655 → 0.659 | 85.6 → 76.8 | 41.9 → 42.9 | 191.7 → 190.2 | 45.4 → 45.9 |
| B | 1.894 → 1.926 | 1.036 → 1.056 | 279.4 → 266.9 | 90.4 → 93.6 | 104.7 → 110.0 | 91.9 → 93.2 |
| C | 0.141 → 0.147 | 0.142 → 0.149 | 317.6 → 280.7 | 97.4 → 102.2 | 34.1 → 34.4 | — |

Repeat the [HTTP comparison](#skip-impossible-transfers) on C with
five fresh servers per configuration. Each server runs one serial
pass and four measured passes. Across all 40 servers each workload
matched its reference responses.

| Policy | Clients | CPU s | Peak MiB | Launch ms | Serial ms | Warm elapsed s | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fixed | 1 | 0.786 → 0.804 | 310.8 → 273.3 | 97 → 106 | 568 → 573 | 0.136 → 0.136 | 8.01 → 7.86 |
| Fixed | 4 | 0.852 → 0.870 | 320.9 → 282.8 | 98 → 106 | 571 → 579 | 0.054 → 0.055 | 9.91 → 10.37 |
| Alternating | 1 | 3.124 → 3.091 | 313.3 → 276.6 | 97 → 107 | 923 → 920 | 2.135 → 2.103 | 132 → 128 |
| Alternating | 4 | 2.929 → 3.077 | 331.4 → 293.3 | 100 → 111 | 919 → 929 | 1.282 → 1.399 | 307 → 301 |

Four clients alternating speeds used 38.1 MiB less at peak. CPU rose
5% and warm elapsed time rose 9% in this run. Compare timings within a
panel. Host speed varied substantially between runs.

Run [three build pairs](#compare-graph-builds) from each source. A
street-only control uses the first OSM extract without GTFS. All 24
rebuilds matched the graph bytes within each group. Loading and saving
the three saved networks and an additional graph revision also
preserved every byte with file and slice readers.

| Source | CPU s | Elapsed s | Peak MiB | Disk MiB |
| --- | ---: | ---: | ---: | ---: |
| A streets | 2.157 → 2.117 | 2.180 → 2.138 | 263.4 → 257.3 | 39.0 |
| A | 3.094 → 3.097 | 3.121 → 3.119 | 263.8 → 257.7 | 50.0 |
| B | 7.486 → 7.492 | 7.509 → 7.520 | 711.3 → 710.3 | 168.3 |
| C | 24.276 → 20.383 | 24.541 → 20.490 | 1,000.4 → 1,030.5 | 216.1 |

Build C was noisy. Individual CPU times across both versions ranged
from 15.3 to 28.3 s. The peak includes PBF decoding, temporary street
storage, timetable compilation and serialization. Provision for the
build separately from the resident server. Four further pairs on C
all reproduced the same file. The median peak changed from 1,047.0
to 1,044.6 MiB, CPU from 14.828 to 14.806 s and elapsed time from
14.935 to 14.891 s. There is no consistent saving during import.

For the combined effect of [skipping transfers](#skip-impossible-transfers)
and compressing street geometry, run both builds again in the same
session. Compare directly with `d81236b`, using the same five pairs of
servers per configuration and the same graph. Responses again matched.

| Policy | Clients | CPU s | Peak MiB | Launch ms | Serial ms | Warm elapsed s | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fixed | 1 | 1.061 → 0.961 | 310.8 → 273.3 | 113 → 129 | 762 → 696 | 0.179 → 0.166 | 10.46 → 9.62 |
| Fixed | 4 | 1.208 → 1.021 | 320.0 → 281.6 | 124 → 126 | 842 → 678 | 0.072 → 0.068 | 12.54 → 12.58 |
| Alternating | 1 | 5.185 → 4.023 | 313.0 → 276.8 | 117 → 121 | 1,455 → 1,122 | 3.720 → 2.677 | 178 → 162 |
| Alternating | 4 | 4.560 → 3.666 | 322.6 → 284.0 | 124 → 137 | 1,490 → 1,159 | 2.269 → 1.632 | 604 → 424 |

With four clients alternating policies, CPU fell 20%, peak RSS 12%
and warm p95 30%. At a fixed speed the four-client p95 changed by
0.04 ms. The combined comparison measures one workload on one graph.
Check [adoption criteria](../ROADMAP.md#conditions-for-adoption)
separately for the intended service.

## Check direct street searches

The [native route driver](#compare-native-journeys) also accepts
`mode` (`walk`, `bike`, `drive` or the default `transit`) and
`walk_intersections` (boolean, default false, enabled only on foot
or in transit). For a [fixture](#measuring-cost-and-accuracy-together)
run, use two executables that read the same graph.

```sh
cat > "$D/direct.ndjson" <<'EOF'
{"date":"2026-07-15","origin":[-77.05,38.9],"destination":[-77.04,38.905],"at_s":46500,"arrive_by":false,"mode":"walk","walk_intersections":true}
{"date":"2026-07-15","origin":[-77.04,38.905],"destination":[-77.05,38.9],"at_s":46500,"arrive_by":true,"mode":"bike"}
EOF
uv run --no-project --python 3.13 python -IB scripts/compare_routes.py \
  "$D/transfer.viafold" "$D/direct.ndjson" --baseline "$BASELINE" --compare-coverage
```

Compare `d45ba67` with the [direct search](../ARCHITECTURE.md#direct-walks-and-bicycle-rides).
Use the same [machine, binaries and graph files](#compact-street-geometry)
apart from the candidate build. Take the first 64 origin points and
clock directions of each native panel. At 46,500 seconds, use Python
3.13 `Random(920748)` reset per row of the table. Draw an angle uniformly
from zero to 2π and a distance uniformly from zero to 1,200 metres on foot
or 3,200 by bike. Move east by distance times cosine and north by
distance times sine. Convert metres using 111,195 m per degree and
the cosine of the origin latitude for longitude. Exchange endpoints
on odd zero-based requests. The two walking panels differ only in
turn costs.

Alternate five fresh process pairs with three passes each. CPU, wall
time, peak RSS and time to the first reply are medians. Warm p50 and
p95 pool the two later passes. **Both** counts shared routes out of 64.
All remaining pairs were unreachable in both builds. **Changed** counts
different replies among these 64 requests, irrespective of repeats.

| Input | CPU s | Wall s | Peak MiB | First ms | Warm p50 ms | Warm p95 ms | Both | Changed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A walk | 0.144 → 0.059 | 0.149 → 0.064 | 70.6 → 69.9 | 24.9 → 26.7 | 0.252 → 0.153 | 2.230 → 0.389 | 40 | 7 |
| A turns | 0.176 → 0.072 | 0.181 → 0.077 | 70.6 → 69.8 | 24.6 → 26.9 | 0.341 → 0.196 | 2.378 → 0.550 | 36 | 0 |
| A bike | 0.404 → 0.217 | 0.413 → 0.226 | 81.0 → 72.3 | 26.0 → 27.2 | 1.131 → 0.647 | 5.563 → 2.882 | 62 | 18 |
| B walk | 0.157 → 0.104 | 0.162 → 0.108 | 245.6 → 245.0 | 75.9 → 79.3 | 0.144 → 0.079 | 1.207 → 0.189 | 40 | 2 |
| B turns | 0.164 → 0.116 | 0.168 → 0.121 | 245.5 → 245.2 | 76.4 → 81.0 | 0.147 → 0.107 | 1.265 → 0.343 | 39 | 0 |
| B bike | 0.398 → 0.243 | 0.410 → 0.251 | 250.1 → 247.8 | 81.8 → 81.0 | 1.026 → 0.544 | 5.326 → 2.401 | 64 | 11 |
| C walk | 0.175 → 0.148 | 0.180 → 0.155 | 267.6 → 267.3 | 101.0 → 111.3 | 0.142 → 0.123 | 1.419 → 0.479 | 41 | 5 |
| C turns | 0.173 → 0.173 | 0.178 → 0.178 | 267.6 → 267.5 | 97.4 → 107.8 | 0.172 → 0.206 | 1.388 → 1.073 | 41 | 0 |
| C bike | 0.385 → 0.378 | 0.394 → 0.389 | 272.5 → 269.9 | 100.2 → 108.0 | 0.789 → 0.759 | 5.708 → 4.284 | 64 | 12 |

All 576 clock and reachability results matched. Inspecting all fields
found 55 replies with a different shape or distance at the same time.
The [unpruned tests](../crates/kernel/src/street/p2p/tests.rs) check
the actual times on graphs with shortcuts and slopes. The p95 fell
in all nine groups. On C the turn-aware median rose by 0.034 ms.
Building the bound on first use can add about 10 ms there.

Run the [individual transit panel](#measure-entrance-walks) at five
pairs and three passes on the same files. No request gained or lost a
journey. The times matched for all 267 shared journeys out of 288.
Eight replies changed a street shape or distance. The 810 additional
requests at seed 182148 had 12 such changes with the same clocks,
vehicles and estimate decisions. The 240 reference replies remained
byte-identical.

| Panel | CPU s | Wall s | Peak MiB | First ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 0.461 → 0.461 | 0.485 → 0.480 | 77.3 → 77.3 | 29.1 → 31.3 | 3.10 → 3.15 |
| B | 1.896 → 1.886 | 1.952 → 1.941 | 256.1 → 256.3 | 96.8 → 100.0 | 8.24 → 8.14 |
| C | 0.499 → 0.509 | 0.521 → 0.530 | 271.2 → 271.0 | 106.6 → 107.8 | 3.07 → 3.09 |

The direct improvements did not carry over to transit consistently.
Access to many stops still uses separate walking trees.

## Compare journey windows

Run `cargo test --locked --test journey_window --test journey_traces`.
The [window tests](../tests/journey_window.rs) repeat each sample with
`route`, compare each representative with its full response, and travel
forward at the departure it reports. The tests also check stop positions
on a loop, exact runs, pooled headways, transfer rules, overnight service
and two realtime replacements. For a deadline, start one second later
and require a miss or an arrival after the deadline.

On 29 December 2026 use the window change based on `7ae61ce`, the
[same host, graphs and tools](#compare-compact-journey-rows) and the
9,186,112-byte release executable. No graph changes were needed.
Take the [96 journeys per network](#measure-entrance-walks) with extended
hours, one worker and zero margins. For zero-based case `i`, enable the
walking preference when `i % 3 == 0`, allow estimates when `i % 4` is 0
or 3 and keep up to `1 + i % 3` choices. Add 265 seconds to get the
end of the range. A step of 65 seconds gives five samples, leaving
five seconds beyond the final one.

| Graph | Found (estimated) | Unreachable | Estimates required | Distinct | Returned | Deadlines replayed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 425 (135) | 50 | 5 | 164 | 136 | 65 |
| B | 330 (230) | 20 | 130 | 85 | 78 | 40 |
| C | 230 (230) | 34 | 216 | 73 | 64 | 29 |

All 1,440 individual outcomes and ranks agreed. The 278 returned
choices matched both the sampled route and the forward replay, including
leg geometry. The limit omitted choices in 37 of 288 windows. All 134
deadline representatives passed the next-second check. The external
comparison grouped the published trip, date, stop IDs, continuation
and known boarding time. The loop fixture separately checks repeated
positions with identical stop IDs.

### Cost per range of clocks

Compare one process sending all the individual requests with another
asking for [windows](protocol.md#sample-a-journey-window). Both use
the same binary over a local stream. Select case `4*i + i%2` for
`i` from 0 to 23, giving twelve departures and twelve deadlines.
Two generated controls use `headway_dwell.zip` (H) and
`dense_frequency.zip` (D) on the grid, with saved graphs of 15,336
and 15,400 bytes. Use A to H on 15 July 2026 with five minutes on
foot, three boardings, 120 minutes overall, zero margins and estimates
allowed. Add `i` seconds to 08:00:00 for even indices or to an arrival
deadline of 08:21:40 for odd indices. Sample each second through the
next minute, 61 clocks in all. Keep up to four choices.

Alternate order across four pairs of fresh processes. Make three
passes of 24 ranges and verify stable response bytes within each
method. Take median child CPU (user plus system), elapsed time and
peak resident memory per process, including startup. Count output
bytes per pass. Pool the last two passes from all runs for the median
and nearest-rank p95 latency of a complete range. All times are in ms.

| Individual → window | CPU | Elapsed | Peak MiB | Bytes |
| --- | ---: | ---: | ---: | ---: |
| H | 180 → 17 | 294 → 27 | 5.75 → 6.02 | 2,947,032 → 93,060 |
| D | 132 → 14 | 190 → 19 | 5.71 → 6.02 | 2,894,328 → 235,644 |
| A | 977 → 705 | 1,033 → 713 | 75.09 → 75.29 | 1,071,692 → 369,990 |
| B | 6,420 → 4,661 | 6,467 → 4,689 | 256.45 → 256.08 | 2,260,494 → 474,490 |
| C | 1,240 → 1,065 | 1,256 → 1,078 | 271.29 → 271.31 | 729,496 → 226,442 |

| Individual → window | Startup through first range | Warm median | Warm p95 |
| --- | ---: | ---: | ---: |
| H | 13.2 → 9.8 | 3.04 → 0.14 | 5.01 → 3.68 |
| D | 6.9 → 5.6 | 2.57 → 0.17 | 4.83 → 0.22 |
| A | 110.8 → 81.9 | 8.17 → 5.38 | 26.36 → 12.94 |
| B | 397.2 → 353.7 | 99.29 → 55.20 | 118.70 → 103.09 |
| C | 347.9 → 342.9 | 9.61 → 6.82 | 21.75 → 19.49 |

The individual calls return every successful itinerary. Windows
return ranked representatives. This comparison includes savings in
serialization, reconstruction and client round trips. It cannot
establish an improvement for one route. Peak memory grew slightly
on four workloads.

To isolate shared endpoint paths and deadline bounds, repeat the
window workload against a local build without these optimizations.
The outputs were byte-identical. CPU fell by 41%, 30% and 25% on
A, B and C respectively. Peak memory rose by 0.89 MiB on B.
Absolute times varied between runs. On a separate four-pair check
of ordinary routes against `7ae61ce`, every response stayed identical,
but warm p95 on C went from 5.88 to 5.97 ms.

## Time-limited pedestrian access

Run `cargo test --locked -p viafold-kernel --lib street::p2p::foot`.
The [differential tests](../crates/kernel/src/street/p2p/foot/tests.rs)
compare the optimized and general street searches in both directions.
Check every accepted state in order, predecessor, incoming edge,
partial exit and stop. Include live labels that improve within one
second, repeated edges at a self-loop, stairs, slopes, signals, synthetic
links, a reload and the separate distance-limited transfer path.

On 29 December 2026 compare the new [timed search](../crates/kernel/src/street/p2p/timed.rs)
based on `ab1e080` against the `5473757` executable. The intervening
commit changed measurement tools and documentation only. The binaries
occupied 9,186,112 → 9,188,624 bytes. Use the same
[host, graph files and tool versions](#compare-compact-journey-rows).
The saved bytes and the graph format are unchanged.

Use one worker, the [mixed policy](#concurrent-requests-across-networks)
at a constant 3.6 km/h, full geometry and no exact entrance override.
For 120 pairs on each network, alternate departures from 07:00 to
08:59:59 and deadlines from 08:00 to 09:59:59. Use the projected
calendars of 15 July 2027 on A and B and 19 January 2027 on C.
Draw two distinct sites per pair from the external inventories,
offset each coordinate independently by up to 0.00055 degrees and
round to seven decimal places. Use Python seeds 192267 to 192269
in graph order. The first panel has 240 distinct input points per
network. To test repeat use, cycle through the first twelve pairs
and keep all 120 clock and direction choices.

Run five alternating pairs of fresh processes. First send `info` to
load the graph. CPU and elapsed seconds cover the whole process.
Peak RSS is in MiB. Latencies are measured on the local stream in
milliseconds, including the complete itinerary. Use the median and
nearest-rank p95 of the 119 requests after the first. Report the
median of each metric across processes.

| Input | CPU s | Elapsed s | Peak MiB | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A new | 0.718 → 0.519 | 0.740 → 0.552 | 75.1 → 74.9 | 5.15 → 3.40 | 11.15 → 10.08 |
| B new | 1.532 → 1.439 | 1.554 → 1.460 | 255.4 → 255.3 | 9.25 → 8.49 | 27.75 → 26.60 |
| C new | 1.524 → 1.435 | 1.536 → 1.447 | 276.2 → 275.6 | 5.00 → 4.17 | 21.10 → 20.56 |
| A repeated | 0.325 → 0.298 | 0.334 → 0.307 | 74.6 → 74.4 | 0.96 → 0.97 | 7.32 → 7.38 |
| B repeated | 1.313 → 1.289 | 1.330 → 1.306 | 255.0 → 255.1 | 7.24 → 7.23 | 21.91 → 21.77 |
| C repeated | 1.214 → 1.202 | 1.227 → 1.215 | 275.0 → 275.4 | 1.96 → 1.88 | 15.22 → 15.47 |

The load through the first information reply took 29.9 → 27.9 ms,
89.2 → 88.8 ms and 110.8 → 108.0 ms on the new panels. The first
routes took 17.0 → 13.9 ms, 27.7 → 27.2 ms and 374.3 → 372.4 ms.
All 7,200 route replies matched byte for byte within their panels,
including 103, 118 and 112 successful journeys per new pass and
120, 120 and 106 per repeated pass. New points reduced CPU by
6–28%. Repetition changed peak memory by less than 0.5 MiB. Warm
p95 increased on two repeated panels.

Repeat a single pair of runs with four variations per network.
Disable turn costs with either whole-second or fractional station
times, shift the repeated clocks and vary transfer policy, then use
the original site coordinates with exact entrance access enabled.
Compare all 1,440 requests including the complete drawings and any
missing answers.

As a control, the [native journey comparison](#compare-native-journeys)
used 96 pairs per graph at default settings for three passes. All
answers matched. These walks still use the original vertex search.
Over five pairs of processes the warm p95 rose from 3.28 to 3.33 ms,
9.39 to 9.96 ms and 3.48 to 3.56 ms. A second run of seven pairs
gave the following results. The p95 increases on B and C persisted
at smaller magnitudes. These tests establish no general p95 gain.

| Input | CPU s | Elapsed s | Peak MiB | Load and first reply ms | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.422 → 0.422 | 0.439 → 0.439 | 77.6 → 77.7 | 30.1 → 29.6 | 0.739 → 0.732 | 2.840 → 2.759 |
| B | 2.160 → 2.144 | 2.223 → 2.210 | 256.2 → 256.3 | 111.9 → 111.7 | 7.062 → 7.043 | 9.279 → 9.509 |
| C | 0.562 → 0.571 | 0.586 → 0.596 | 271.3 → 271.2 | 120.4 → 119.5 | 0.782 → 0.785 | 3.529 → 3.553 |

## Replay a walking extent

For a direct walk, a retained list of vertices costs four bytes per
vertex or directed state. A [bounding box](../crates/kernel/src/street/p2p/area.rs)
and the starting edge cost 20 bytes in total, outside of the exact
paths to platforms. Use the complete access tree when capturing the
extent. Holes can trigger an additional street search. A limit beyond
the tree's coverage always requires a search. The [trace test](../crates/kernel/src/street/p2p/trace.rs)
checks the byte boundary, the direct decision at 121 destinations
and the entire chain of each retained platform. [Single routes](../tests/walk_reuse.rs)
on a reloaded graph check the seconds before, at and after the
direct walking limit, including drawings.

Compare the change based on `42703db` with that revision on the
[time-limited walks](#time-limited-pedestrian-access) above. Keep
the graphs, build flags, seeds, workstation, clocks, output and
five alternating pairs of processes. The release executables span
9,188,624 → 9,188,032 bytes. The graph files did not change.
In a third panel, take the repeated pairs, add 17 seconds to the
clocks and cycle through boarding allowances of 1, 60, 90 and 35
seconds every twelve requests. Alternate the placement of transfer
slack after the minimum or the walk.

| Input | CPU s | Elapsed s | Peak MiB | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A repeated | 0.270 → 0.251 | 0.278 → 0.259 | 74.6 → 74.0 | 0.87 → 0.81 | 6.86 → 6.25 |
| B repeated | 1.302 → 1.292 | 1.318 → 1.307 | 255.1 → 254.8 | 7.23 → 7.20 | 21.49 → 21.78 |
| C repeated | 1.197 → 1.182 | 1.209 → 1.194 | 275.2 → 275.0 | 1.84 → 1.50 | 15.48 → 15.33 |
| A new | 0.511 → 0.514 | 0.520 → 0.523 | 75.0 → 74.8 | 3.44 → 3.43 | 10.05 → 9.94 |
| B new | 1.432 → 1.432 | 1.455 → 1.454 | 255.4 → 255.2 | 8.34 → 8.30 | 26.58 → 26.28 |
| C new | 1.438 → 1.439 | 1.451 → 1.452 | 275.8 → 275.5 | 4.16 → 4.19 | 20.53 → 20.51 |
| A shifted | 0.309 → 0.299 | 0.318 → 0.308 | 74.9 → 74.5 | 1.05 → 0.97 | 7.82 → 7.70 |
| B shifted | 1.310 → 1.285 | 1.328 → 1.302 | 255.0 → 254.8 | 6.96 → 6.89 | 22.71 → 21.31 |
| C shifted | 1.250 → 1.233 | 1.262 → 1.245 | 275.4 → 275.1 | 2.83 → 2.83 | 14.44 → 14.48 |

All 10,800 responses agreed across builds. On repeated inputs, load
through the information reply took 24.3 → 24.0, 85.2 → 90.7 and
108.2 → 107.6 ms. First replies took 11.9 → 11.6, 25.5 → 26.8 and
375.4 → 368.0 ms. CPU decreased on the repeated and shifted pairs.
The p95 rose on B repeated and C shifted. On the separate default
[96-pair control](#compare-native-journeys) with three passes and five
pairs of processes, warm p95 changed from 3.30 to 1.55, 9.72 to 9.38
and 3.53 to 3.56 ms. Compare another 1,440 responses with whole or
fractional station costs without turns, exact entrance access or
speeds alternating between 3.6, 4.5 and 5.4 km/h. All matched.

To isolate retention from peak RSS, instrument a separate build
at successful lookups and insertions in the [walk store](../crates/kernel/src/itinerary/options/endpoints/cache.rs).
Count hits and record the maximum of the store's payload byte
counter. Run one fresh process per panel and compare the complete
replies. These builds used no optional features and no link-time
optimization. Exclude their timings. In the repeated panel both
versions retained all 24 endpoint walks by the end.

| Input | Peak retained bytes | Endpoint hits out of 240 | Street searches for transfers |
| --- | ---: | ---: | ---: |
| A repeated | 888,380 → 362,780 | 199 → 210 | 131 → 131 |
| B repeated | 638,792 → 327,180 | 203 → 211 | 97 → 97 |
| C repeated | 424,852 → 184,840 | 207 → 216 | 121 → 121 |

Payload fell by 49–59% on these pairs. The smaller walks could
enter sooner under the same admission policy. On new points both
builds recorded zero hits. The same 256 KiB admission threshold
let 18, 19 and 30 first visits enter, up from 7, 11 and 15.

## Reuse directed transfers

A [verified walk](../crates/kernel/src/itinerary/transfer_paths.rs)
between two stop vertices can be reused in the same direction with
the same street costs. To check the boundary, run the [store tests](../crates/kernel/src/itinerary/options/endpoints/cache/tests.rs)
and [concurrent plans](../tests/walk_reuse.rs).

```sh
cargo test --locked -p viafold-kernel --lib itinerary::options::endpoints::cache
cargo test --locked --test walk_reuse
```

Compare the change based on `4ed4329` with that revision, using the
[same inputs, builds and measurement procedure](#replay-a-walking-extent)
on 29 December 2026. Binary sizes were 9,188,032 → 9,190,832 bytes.
Use the same saved graphs. All 10,800 responses in the five pairs
of processes agreed, including street geometry. CPU and elapsed
seconds include graph load and the first reply. Median and p95
latencies exclude the first route.

| Input | CPU s | Elapsed s | Peak MiB | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A repeated | 0.261 → 0.220 | 0.269 → 0.227 | 74.1 → 74.1 | 0.83 → 0.71 | 6.37 → 4.60 |
| B repeated | 1.275 → 1.310 | 1.292 → 1.326 | 254.9 → 254.9 | 6.99 → 7.23 | 21.60 → 22.24 |
| C repeated | 1.193 → 1.105 | 1.206 → 1.117 | 275.1 → 275.1 | 1.49 → 0.84 | 15.33 → 11.27 |
| A new | 0.515 → 0.505 | 0.524 → 0.514 | 74.9 → 74.6 | 3.45 → 3.41 | 10.01 → 9.86 |
| B new | 1.413 → 1.448 | 1.436 → 1.471 | 255.2 → 255.2 | 8.31 → 8.51 | 26.19 → 27.12 |
| C new | 1.430 → 1.382 | 1.443 → 1.394 | 275.5 → 275.5 | 4.21 → 3.96 | 20.47 → 18.92 |
| A shifted | 0.297 → 0.268 | 0.306 → 0.276 | 74.5 → 74.0 | 0.96 → 0.92 | 7.79 → 6.69 |
| B shifted | 1.290 → 1.289 | 1.307 → 1.306 | 254.8 → 254.8 | 6.88 → 6.86 | 21.31 → 21.70 |
| C shifted | 1.246 → 1.151 | 1.259 → 1.163 | 275.1 → 275.1 | 2.84 → 2.55 | 14.50 → 12.06 |

For repeated pairs, load through the initial information reply took
24.4 → 24.2, 89.7 → 89.0 and 108.2 → 107.6 ms. The first journeys
took 11.9 → 12.0, 25.9 → 27.4 and 372.7 → 372.5 ms. On the separate
[default-policy panel](#compare-native-journeys) of 96 pairs with
five repetitions of three passes, warm p95 changed from 1.51 to
1.56, 9.46 to 9.49 and 3.56 to 2.41 ms.

As a separate check, count successful transfer lookups and calls
to the directed street search in the two [instrumented builds](#replay-a-walking-extent).
Compare the same 120 queries once per panel. Include both endpoint
and transfer data in the peak payload.

| Input | Street searches | Transfer hits | Peak retained bytes |
| --- | ---: | ---: | ---: |
| A repeated | 131 → 53 | 78 | 362,780 → 366,832 |
| B repeated | 97 → 24 | 73 | 327,180 → 328,972 |
| C repeated | 121 → 27 | 94 | 184,840 → 193,512 |
| A new | 108 → 94 | 14 | 277,140 → 280,028 |
| B new | 94 → 86 | 8 | 264,960 → 267,260 |
| C new | 145 → 93 | 52 | 266,220 → 275,700 |

The repeated and shifted panels kept 210, 211 and 216 endpoint hits.
The shifted pairs still reused 75, 74 and 90 transfers after changes
to boarding and transfer policy. In the repeated panel the number of
transfer searches fell by 60–78%. On B this saved work on the street
but the full journey still took longer.

Repeat B with seven alternating pairs. On repeated, new and shifted
inputs CPU seconds changed from 1.048 to 1.063, 1.427 to 1.449 and
1.281 to 1.294. The corresponding p95s increased from 17.71 to
18.11, 26.30 to 26.93 and 21.35 to 21.69 ms. Keep that regression
open. Another 1,440 complete responses matched under the four
policy variations of the earlier experiment.

Check the [fixed-speed HTTP panel](#concurrent-requests-across-networks)
in three alternating pairs with one and four clients. Each build
served 24 serial references and four more passes per process. All
4,320 replies matched. The table shows medians across the three
runs. Total process CPU and peak RSS include startup and serial
references. Warm elapsed time and latency cover the four replays.
Latency varied substantially. On A with four clients, for example,
the p95 ranged from 19.7 to 28.5 ms before and 19.9 to 28.9 ms
after the change.

| Network | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.49 → 0.40 | 76.8 → 76.8 | 0.32 → 0.24 | 1.25 → 1.20 | 19.12 → 8.79 |
| A | 4 | 0.72 → 0.82 | 92.2 → 91.9 | 0.14 → 0.16 | 4.36 → 4.81 | 23.02 → 26.39 |
| B | 1 | 1.13 → 1.15 | 256.8 → 256.9 | 0.82 → 0.83 | 7.94 → 8.03 | 20.22 → 20.35 |
| B | 4 | 1.41 → 1.43 | 264.5 → 265.7 | 0.30 → 0.30 | 10.51 → 10.44 | 23.25 → 23.89 |
| C | 1 | 1.33 → 1.08 | 273.8 → 274.1 | 0.31 → 0.21 | 1.72 → 1.16 | 10.45 → 6.83 |
| C | 4 | 1.21 → 1.26 | 281.1 → 281.4 | 0.11 → 0.10 | 2.74 → 3.27 | 11.82 → 10.71 |

## Limit the last useful boarding

On 29 December 2026 use `6545cbf` as the control. First change just
the [period index](../crates/kernel/src/options/search/periods.rs).
Then include the [boarding cutoff](../crates/kernel/src/options/search.rs).
Run on the same [host and graph files](#compare-compact-journey-rows).
The three release executables occupied 9,190,832, 9,188,416 and
9,188,352 bytes in that order. The saved graphs are unchanged.

Use the [new and repeated locations](#time-limited-pedestrian-access)
with five alternating pairs of fresh processes, one worker, geometry
and 120 queries each. Check the full response bytes. CPU, elapsed
time and peak RSS include load. Report medians across processes,
excluding just the first request from the latency distribution.

Only B had active frequency blocks. Over 38,416 templates, the
bounds fell from 20,344 to 10,172 bytes. The entire service index
fell from 5,819,648 to 5,809,476 bytes. With only this change, CPU
went from 1.453 to 1.431 s for new pairs and 1.310 to 1.290 s for
repeated pairs. The p95s went from 27.20 to 26.79 and 22.48 to
22.10 ms. All 2,400 replies agreed.

Compare the complete change with the control over 7,200 replies.

| Input | CPU s | Elapsed s | Peak MiB | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A new | 0.506 → 0.502 | 0.515 → 0.511 | 74.6 → 74.9 | 3.43 → 3.39 | 9.91 → 9.76 |
| B new | 1.460 → 1.171 | 1.482 → 1.210 | 255.2 → 255.4 | 8.46 → 7.56 | 27.40 → 18.01 |
| C new | 1.384 → 1.383 | 1.396 → 1.395 | 275.7 → 275.7 | 3.96 → 3.95 | 18.96 → 19.13 |
| A repeated | 0.246 → 0.243 | 0.255 → 0.252 | 73.9 → 74.1 | 0.79 → 0.79 | 5.31 → 5.16 |
| B repeated | 1.279 → 1.050 | 1.295 → 1.067 | 254.9 → 254.9 | 7.05 → 6.60 | 22.16 → 15.79 |
| C repeated | 1.074 → 1.076 | 1.086 → 1.088 | 275.1 → 275.2 | 0.83 → 0.84 | 11.35 → 11.24 |

All replies matched. On new pairs the initial information query
took 26.5 → 26.0, 94.8 → 85.9 and 107.2 → 107.8 ms. First journeys
took 13.3 → 13.0, 29.0 → 23.5 and 374.3 → 378.5 ms. Only B had
a large improvement. Check the higher p95 on C new and the small
increases in peak RSS before drawing conclusions about other networks.

Run the [default native panel](#compare-native-journeys) in four
pairs of processes with three passes each. All route bytes agreed.
The warm p95s went from 1.546 to 1.542, 9.376 to 8.626 and 2.438
to 2.442 ms. Split B by direction for another five pairs, comparing
just the compact index against the complete change. Each process
handled 48 queries three times.

| Direction | CPU s | Elapsed s | Peak MiB | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Depart | 1.175 → 1.042 | 1.206 → 1.073 | 255.7 → 256.2 | 7.25 → 6.29 | 9.90 → 7.81 |
| Arrive | 1.086 → 1.092 | 1.123 → 1.125 | 254.5 → 254.6 | 7.05 → 7.05 | 8.91 → 8.94 |

A separate attempt to bound overtaking with the largest difference
in downstream travel times used about 6% more CPU on this departure
panel. Keep the existing overtaking scan. The [regression tests](../crates/kernel/src/options/search/periods/tests.rs)
compare it with a scan without period or destination bounds. Include
a loop, both wait policies, exact departures, clipped buckets and
mixed publication evidence. In an early cutoff prototype a ride
of 80 seconds followed by one second on foot disappeared at a trip
limit of 81 seconds. Test the previous, exact and next second with
and without that last walk.

To separate work from timing noise, count the template IDs returned
by the period filter at each call on B. Use one extra pass per panel
in separate instrumented builds, excluded from the timing results.
These are visits before checking the individual periods and boarding
rules. One template may have multiple periods.

| Input | Direction | Control | Smaller bounds | Smaller bounds and cutoff |
| --- | --- | ---: | ---: | ---: |
| New | Forward | 19,011,494 | 19,011,718 | 10,033,248 |
| Repeated | Forward | 19,839,311 | 19,839,599 | 9,700,756 |
| New | Reverse | 1,839,747 | 1,839,747 | 1,839,747 |
| Repeated | Reverse | 1,902,833 | 1,902,833 | 1,902,833 |

Outward rounding admits a few more candidates. The new boarding
limit cuts forward visits by 47–51%. Reverse visits do not change.

## Count remaining boardings

On 29 December 2026 compare `56111f6` and the [first reverse round](../crates/kernel/src/options/search/reverse.rs)
with the [same host, graph files](#compare-compact-journey-rows) and
[new and repeated pairs](#time-limited-pedestrian-access). Use five
alternating pairs of fresh processes. Control and candidate binaries
occupied 9,188,352 and 9,188,176 bytes. All 7,200 replies matched.

| Input | CPU s | Elapsed s | Peak MiB | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A new | 0.506 → 0.496 | 0.515 → 0.505 | 74.8 → 75.1 | 3.41 → 3.45 | 9.65 → 7.66 |
| B new | 1.207 → 1.118 | 1.230 → 1.140 | 255.3 → 255.3 | 7.70 → 7.79 | 18.72 → 13.23 |
| C new | 1.387 → 1.323 | 1.399 → 1.336 | 275.7 → 276.6 | 3.97 → 4.23 | 18.86 → 21.03 |
| A repeated | 0.243 → 0.226 | 0.252 → 0.235 | 74.2 → 74.3 | 0.79 → 0.79 | 5.23 → 4.62 |
| B repeated | 1.054 → 0.972 | 1.070 → 0.989 | 254.8 → 254.8 | 6.57 → 6.61 | 15.16 → 11.25 |
| C repeated | 1.077 → 0.951 | 1.089 → 0.963 | 275.2 → 275.3 | 0.83 → 0.86 | 11.34 → 11.44 |

On new points, time to the first information reply was 26.6 → 26.6,
88.3 → 88.2 and 107.7 → 107.3 ms. First routes took 12.9 → 13.4,
24.5 → 24.6 and 373.9 → 370.8 ms. A second comparison on C, seven
pairs, confirmed the higher p95 on new points (18.69 → 21.03 ms)
and repeated points (11.33 → 11.57 ms). CPU fell on both.

In separate builds, record arena lengths at the end of each forward
probe and actual allocation capacities for each reverse table. Sum
labels over one pass of the 120 queries. The first round adds one
byte per stop per active table plus a 16-byte slice descriptor on
this host. A worker sharing multiple windows counts the array against
the [same 512 KiB limit](../crates/kernel/src/itinerary/options/clocks/hints.rs).
An individual prediction without a table uses no additional array.

| Network | Extra bytes per table | Labels, new | Labels, repeated |
| --- | ---: | ---: | ---: |
| A | 2,916 | 193,747 → 176,159 | 233,835 → 197,674 |
| B | 23,229 | 418,638 → 355,335 | 430,176 → 383,693 |
| C | 10,336 | 361,513 → 253,417 | 367,585 → 249,757 |

The first round reduces label counts by 9–32% at equal probe counts.
On B, forward frequency template visits fell from 10,033,248 to
5,900,715 on new points and from 9,700,756 to 6,688,593 on repeated
points. A separate prototype kept an extra pickup limit per pattern
position. Its p95 rose from 8.92 to 9.17 ms on the 48 default-policy
deadlines. Leave that array out.

For the [default native queries](#compare-native-journeys), use four
pairs of processes with three passes of all 96 queries. Replay p95
changed from 1.54 to 1.54, 8.40 to 8.74 and 2.47 to 2.39 ms.
For the 48 deadlines alone, five pairs of three passes each gave
2.71 → 2.55, 9.25 → 9.17 and 2.00 → 1.92 ms. Small differences
depend on the mix and order of calls.

### When transfer costs are paid

On C split the 120 mixed-policy requests into two groups of 60 by
clock direction. Use five pairs of fresh processes with two passes.
The first pass below includes the very first journey. The second
pass repeats all requests in order.

| Input | First pass p95 ms | Repeat pass p95 ms |
| --- | ---: | ---: |
| New points, departure | 35.49 → 35.55 | 4.76 → 4.70 |
| New points, deadline | 26.92 → 27.88 | 8.28 → 6.49 |
| Repeated points, deadline | 13.59 → 8.58 | 5.25 → 3.38 |

Count newly priced [transfer rows](../crates/kernel/src/transit/speed.rs)
in separate builds in the original mixed order. Both prices and
arrival limits depend on the request. The number of rows fell from
1,817 to 1,691 on new points and 1,395 to 1,008 on repeated points.
Some work shifted to later queries. For example, the second new
query prepared 512 → 266 rows but the 45th prepared 22 → 64,
including 3.1 → 13.6 ms of transfer searches in that instrumented
pass. Compare cold and warm queries separately when changing the
transfer search.

### Price each transfer once

On a timed transfer at another walking speed, collect stops during
the search. Count vertices in the [optimistic search](../crates/kernel/src/transit/speed/lower.rs)
and stop the [priced search](../crates/kernel/src/transit/walk/transfers.rs)
only after every one has settled. The count adds eight bytes to
each slot on this host (24 → 32) within the existing 2 MiB limit.
A full cache or an unreachable last vertex requires searching the
entire radius. The shared [integer queue](../crates/kernel/src/street/router/radix.rs)
indexes nonempty buckets and returns single entries directly.

To isolate the changes, compare the [boarding budget](#count-remaining-boardings)
alone with the new queue on new and repeated points. Follow the
same five-pair procedure, always alternating process order. All
7,200 replies matched. CPU time on C fell from 1.377 to 1.263 s
and from 0.955 to 0.900 s. On A and B changes were within 2%. On
B, p95 rose from 11.07 to 11.37 ms on repeated points.

Next, hold the new queue fixed and use a stop count only for rows
with a cached bound. On C the p95 changed from 19.78 to 19.25 ms
for new points, 11.06 to 10.70 ms on repeats and 10.91 to 10.69 ms
with shifted clocks. CPU fell by 0.6–2.8%. All 3,600 replies matched.
The final version also collects stops directly on a cache miss.

To check the stopping condition on three saved graphs, request a
lower row at every stop, then read the exact rows in reverse order.
Use walking speeds 2.7, 3.6, 4.4, 5.1 and 7.2 km/h with each of
the three station clocks. Compare every element in order. All
546,495 rows matched. Compare the 70,380 rows with time-dependent
costs to a separate walk of the full physical radius. Of these,
59,906 had a stop count available. The remaining rows used either
the unrestricted walk or the original table. The other 476,115 rows
are speed-independent controls checked against the saved transfers.

For the combined change, compare `56111f6` with the boarding count,
queue and transfer search together. Use the same three graphs and
[paired queries](#count-remaining-boardings). CPU and wall include
load, the first route and the following 119 routes. Latency omits
the first route. All times are medians over five process pairs.

| Input | CPU s | Elapsed s | Peak MiB | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A new | 0.427 → 0.415 | 0.435 → 0.423 | 74.8 → 74.6 | 2.86 → 2.85 | 8.18 → 6.46 |
| B new | 1.191 → 1.057 | 1.213 → 1.079 | 255.3 → 254.9 | 7.78 → 7.35 | 17.71 → 12.55 |
| C new | 1.374 → 1.242 | 1.386 → 1.253 | 275.7 → 275.8 | 3.94 → 4.16 | 18.75 → 19.17 |
| A repeated | 0.245 → 0.225 | 0.253 → 0.233 | 74.1 → 73.8 | 0.79 → 0.79 | 5.16 → 4.43 |
| B repeated | 1.051 → 0.983 | 1.069 → 1.000 | 254.9 → 254.6 | 6.65 → 6.61 | 15.86 → 11.17 |
| C repeated | 1.077 → 0.892 | 1.089 → 0.904 | 275.2 → 274.8 | 0.83 → 0.85 | 11.28 → 10.71 |

All 7,200 replies matched. The binaries occupied 9,188,352 and
9,187,200 bytes. With new points the first information reply took
22.8 → 22.7, 85.3 → 84.5 and 108.0 → 106.6 ms. First routes took
11.2 → 11.5, 23.3 → 23.1 and 373.5 → 338.6 ms. CPU fell by 3–17%
across these panels. On C the first route improved, but subsequent
new points still showed a 0.42 ms increase at p95. Peak memory
stayed within 0.4 MiB in these measurements.

[Native replay](#compare-native-journeys) with the default policy
used four pairs of processes and three passes of 96 queries each.
The p95 changed from 1.55 to 1.54, 8.87 to 8.38 and 2.44 to 2.42 ms.

Use the [fixed-speed HTTP panel](#concurrent-requests-across-networks)
with three alternating pairs, 24 serial references and four warm
passes. All 4,320 replies matched. CPU and peak RSS cover the full
server lifetime. Wall time and latency below cover warm requests.

| Input | Clients | CPU s | Peak MiB | Warm s | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.347 → 0.339 | 76.9 → 76.8 | 0.201 → 0.192 | 1.03 → 1.03 | 7.49 → 6.26 |
| A | 4 | 0.623 → 0.610 | 93.3 → 93.5 | 0.124 → 0.120 | 3.72 → 3.79 | 19.74 → 18.07 |
| B | 1 | 1.023 → 1.080 | 257.0 → 256.9 | 0.741 → 0.751 | 7.36 → 7.64 | 14.70 → 13.24 |
| B | 4 | 1.476 → 1.643 | 266.4 → 270.5 | 0.293 → 0.326 | 10.84 → 12.32 | 19.83 → 22.05 |
| C | 1 | 1.043 → 0.932 | 274.1 → 274.1 | 0.206 → 0.187 | 1.12 → 1.16 | 6.67 → 4.60 |
| C | 4 | 1.190 → 1.153 | 281.7 → 281.1 | 0.100 → 0.098 | 3.24 → 3.42 | 10.87 → 8.84 |

### Control for HTTP run order

The B regression above also appeared with seven pairs (four-client
CPU 1.359 → 1.580 s, p95 18.96 → 21.19 ms). Reversing the binaries
for six pairs gave 1.421 → 1.594 s and 18.42 → 22.68 ms. Even
comparing the same candidate executable to itself over six pairs
gave 1.419 → 1.571 s and 18.28 → 21.38 ms. With one client the same
self-comparison gave 1.009 → 1.113 s and 12.62 → 13.82 ms. The
first driver reversed both loops together. One binary always ran
first at a change of concurrency. These results cannot establish
the CPU or latency cost of this change.

Run the same 24 requests through the CLI as a control. Five process
pairs, each with five passes, gave 1.077 → 1.067 s total CPU. All
1,200 replies matched. The first pass of 24 requests took 47 probes
on both versions. Forward template visits fell from 1,186,838 to
1,063,476 and reverse visits held at 460,145.

### Hold HTTP concurrency fixed within a group

Repeat the [run order control](#control-for-http-run-order) on
29 December 2026 using [the grouped driver](../scripts/compare_http.py).
Use six process pairs per client count. Keep the same 24 requests,
four warm passes, hardware, graph files and binaries (`56111f6` and
`0c977cc`). Each process receives the same serial pass first.
In the B self-comparison the median paired CPU change was −0.66%
with one client and +0.09% with four. The corresponding changes in
p95 were −2.03% and +1.11%.

All 8,640 replies matched across the three networks. The columns
below are medians of measurements on each binary. Use paired ratios
for regression checks. At four clients on B, for example, the median
paired changes were −0.04% in CPU, +3.30% in p50 and −4.93% in p95.

| Input | Clients | CPU s | Peak MiB | Warm s | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.411 → 0.396 | 77.0 → 76.7 | 0.236 → 0.225 | 1.20 → 1.19 | 8.97 → 7.46 |
| A | 4 | 0.891 → 0.845 | 94.2 → 93.2 | 0.175 → 0.166 | 5.12 → 5.12 | 27.47 → 24.94 |
| B | 1 | 1.074 → 1.078 | 257.1 → 257.0 | 0.768 → 0.780 | 7.62 → 7.83 | 15.55 → 13.50 |
| B | 4 | 1.486 → 1.505 | 266.5 → 268.1 | 0.297 → 0.302 | 11.00 → 11.60 | 20.26 → 19.79 |
| C | 1 | 1.045 → 0.932 | 274.1 → 274.0 | 0.207 → 0.188 | 1.14 → 1.15 | 6.78 → 4.63 |
| C | 4 | 1.240 → 1.132 | 281.6 → 280.7 | 0.100 → 0.094 | 3.18 → 3.30 | 10.92 → 8.78 |

Reverse the inputs on B and run six more pairs. With `0c977cc` first
and `56111f6` second, CPU changed by +0.77% and +1.66% at one
and four clients. The p95 changed by +13.71% and +6.43% in that
order. The B tail improvement held in both comparisons. The small
increase in median latency at four clients varied with run order.
The fixed-speed comparison does not cover frequent changes of speed.

## Prepare a fare matrix

See [repeated stops in the fare table](measurements/fare-tables.md)
for long loops and cancellation. The [fare round comparison](measurements/fare-rounds.md)
covers the first and repeated windows, peak memory and allocation
requests with up to eight readers. Use the [shared policy example](measurements/fare-policies.md)
to separate the cost of price rules from timetable construction.
The [scheduled comparison](measurements/scheduled-fares.md) includes
a public workload with overtaking, checks against individual calls
and repeated batches with different process orders.

On 29 December 2026 compare `eac1a16` with [one timetable per
query](../crates/kernel/src/transit/matrix/timetable.rs). Use the
[same host and saved graphs](#compare-compact-journey-rows).
Link a release Rust driver to each kernel, compiled separately
from the measurements. The two drivers occupy 1,613,240 and
1,609,880 bytes.

Use the first four origins and the first origin plus the first
two destinations from the [new pairs](#time-limited-pedestrian-access)
on each network. Keep the same service dates. Charge 2.50 per
boarding without discounts. For each cap of 2.49, 2.50 and 5.00,
prepare one [batch](advanced.md#reuse-a-transit-query-across-departure-times)
with access reuse. Request departure seconds 28,500, 29,317 and
28,500, two minutes per window, two draws per minute, seed 1729
and percentiles 10, 50 and 90. Use up to two rides, 12 minutes
walking at 3.6 km/h and 60 minutes per trip.

Compare each batch against separate calls on the earlier kernel.
The 972 values (4 × 3 pairs, three percentiles, three windows, three
fare caps and three networks) matched with one and four workers,
including 469 missing values. Run the same panel without a fare
structure as a control. Across five alternating pairs per setting
all 38,880 entries matched. These tests check an implementation
change within Viafold. They do not validate local fare policies.

In separate builds, count the payload of the trip-major time columns
and the allocated draw slots. A batch that reads only stop-major
tables no longer builds the other columns. The previous fare setup
also made one draw plan per origin per window in addition to the one
at preparation. With four origins and three windows this falls from
13 to one. Draw offsets and generator state stay private to each
search. No frequency slots are allocated on the two scheduled graphs.

| Graph | Time columns avoided per batch, bytes | Draw slots per plan before → after, bytes | Prepare ms | Peak during preparation MiB |
| --- | ---: | ---: | ---: | ---: |
| A | 2,008,544 | 9,264 → 0 | 1.18 → 0.90 | 73.8 → 72.0 |
| B | 4,567,920 | 1,283,888 → 1,283,888 | 6.27 → 3.46 | 261.3 → 254.1 |
| C | 1,787,972 | 28,584 → 0 | 4.15 → 2.67 | 282.8 → 280.4 |

The last two columns measure preparation alone with one worker and
all three caps, no routing. The peak covers the whole process.
Do not multiply the size of one plan by the number of constructions
to estimate the peak. Most constructions happen at different times.

For the full runs report process CPU, elapsed time and peak RSS,
including startup. Load includes graph loading, point input and the
generic fare policy. Take the median within each process for the
first matrix of each batch and separately for its next two calls.
The table reports the medians across the five processes per build.

| Graph | Workers | CPU s | Elapsed s | Peak MiB | Load ms | First ms | Warm ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.070 → 0.071 | 0.071 → 0.073 | 74.9 → 72.9 | 25.0 → 24.9 | 3.16 → 3.38 | 2.46 → 2.61 |
| A | 4 | 0.102 → 0.100 | 0.066 → 0.064 | 89.3 → 87.2 | 34.0 → 33.9 | 1.69 → 1.71 | 1.13 → 1.14 |
| B | 1 | 1.474 → 1.454 | 1.477 → 1.457 | 270.3 → 261.9 | 88.1 → 87.0 | 197.57 → 196.42 | 204.80 → 201.90 |
| B | 4 | 2.197 → 2.194 | 0.936 → 0.916 | 311.6 → 297.5 | 129.0 → 129.0 | 102.56 → 102.28 | 106.82 → 109.31 |
| C | 1 | 0.150 → 0.144 | 0.151 → 0.145 | 283.7 → 281.4 | 104.3 → 104.3 | 1.94 → 1.97 | 1.42 → 1.39 |
| C | 4 | 0.162 → 0.155 | 0.142 → 0.135 | 325.1 → 322.8 | 103.9 → 103.4 | 1.53 → 1.54 | 0.52 → 0.55 |

The main benefit is memory during fare preparation. Peak RSS fell
by 2.0–14.1 MiB across these six runs. Total CPU rose by 1 ms on
A with one worker. Warm latency increased on four of the six panels.
Without fares, peak RSS stayed within 0.2 MiB. On B, most CPU time
still goes into routing after preparation.

## Prepare scheduled itineraries

For the replacement of the earlier Rust entry points, see the
[paired itinerary migration](measurements/paired-itineraries.md).
It compares first and repeated batches, alternative grouping and
the effect on the sampled fare search.

On 29 December 2026 run the [Rust adapter audit](accuracy.md#replay-each-change)
with release builds on the [matrix host and graphs](#compare-compact-journey-rows).
Link a kernel driver to each revision. Load once, then run the same
120 pairs five times with four workers. Alternate binaries in successive
process pairs. Report medians. CPU, elapsed time and peak RSS cover
the entire process. Measure loading and individual batches separately.
Warm time is the median of the final four batches. The drivers occupy
2,023,680 bytes on `cc90061` and 2,027,760 bytes on `fd45307` and
the single-table revision.

On A compare `fd45307` with the removal of the unused range table.
The scheduled fare search still validates active runs before the first
pair. Six pairs of processes agreed on departure, duration and a digest
of vehicle and stop identities, waits, leg times and geometry. A separate
run on A, B and C with and without fares matched all 720 results,
including missing journeys.

On C compare `cc90061` with the single-table revision in four process
pairs. This comparison includes the **correction to transfer feasibility**
and a different departure sampler. Two connections below the required
minimum disappear. Never take the faster earlier result as a valid
substitute for a passenger search.

| Network and fare | CPU s | Elapsed s | Peak MiB | Load ms | First batch ms | Warm batch ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A priced | 1.862 → 1.717 | 0.528 → 0.509 | 80.9 → 80.6 | 41 → 40 | 93.8 → 87.2 | 93.0 → 87.5 |
| C unpriced | 2.059 → 2.355 | 0.714 → 0.766 | 272.1 → 271.6 | 166 → 162 | 106.3 → 113.2 | 103.6 → 119.1 |
| C priced | 1.269 → 2.319 | 0.516 → 0.753 | 276.3 → 271.4 | 168 → 158 | 80.2 → 111.8 | 62.8 → 116.5 |

The largest cost increase occurs with fares on C. This revision
creates a fresh search index on every call. The high-level journey
API already reuses one per immutable graph.

### Reuse the passenger index between calls

Repeat the [scheduled itinerary test](#prepare-scheduled-itineraries)
on B and C, the two networks that select the passenger search.
Compare `40b7970` with the graph-owned cache. The new driver occupies
2,041,152 bytes. Use four alternating process pairs per case. Check
the first batch digest for each process. Separately compare the full
itineraries on fresh loads with one and four workers. All 720 results
across A, B and C matched, including empty lists. Individual
`trip_options` calls on a third load agreed on B and C.

| Network and fare | CPU s | Elapsed s | Peak MiB | Load ms | First batch ms | Warm batch ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B unpriced | 5.862 → 5.998 | 1.692 → 1.659 | 266.2 → 268.1 | 135 → 138 | 280.6 → 304.6 | 316.4 → 292.1 |
| B priced | 5.830 → 6.122 | 1.688 → 1.696 | 266.0 → 268.4 | 134 → 143 | 275.2 → 319.0 | 313.9 → 293.6 |
| C unpriced | 2.361 → 2.094 | 0.773 → 0.727 | 271.7 → 273.6 | 167 → 166 | 114.0 → 120.6 | 119.2 → 98.5 |
| C priced | 2.376 → 2.131 | 0.782 → 0.689 | 271.4 → 273.6 | 172 → 169 | 114.6 → 120.1 | 119.8 → 97.7 |

The first batch took longer in all four cases. Holding bounded
walks and destination bounds between batches added up to 2.4 MiB.
Warm batches took 6–18% less wall time. CPU increased by 2–5%
on B and fell by 10–11% on C. The earlier unconstrained fare sampler
on C was still faster. It missed both short changes in this panel.

As a second workload repeat the first twelve pairs ten times per
batch with the same fare cap. On C the warm median fell from 19.8
to 4.4 ms, CPU from 0.429 to 0.243 s and process time from 0.204
to 0.143 s. Peak RSS stayed at 269.5 MiB to within 0.1 MiB. On B
the warm median rose from 311.7 to 330.2 ms, CPU from 5.806 to
6.400 s and process time from 1.666 to 1.745 s. Peak RSS fell from
266.7 to 265.8 MiB. Repeating an endpoint alone does not establish
a speedup. Profile boarding and street work separately before
changing the cache budgets.

## Reload geometry with little prefix sharing

On 29 December 2026 compare `cb5cb98` with the [two-column
decoder](../crates/kernel/src/street/columns/points.rs) on the
[same host](#compare-compact-journey-rows). Build both release
binaries separately with HTTP enabled. They occupy 9,116,400 and
9,187,536 bytes. Repeat the [spaced grid](#detect-performance-regressions)
at side 320. Its 2,041,600 shape points all start new runs. Allocating
a third array of coordinate pairs to expand them cost 15.58 MiB.
The loader now drops only the directory and keeps the existing high
and low columns. A build counts shared prefixes before allocating
either column.

Four alternating [builder pairs](#compare-graph-builds) produced
identical 72,724,928-byte graphs. Median CPU fell from 0.655 to
0.649 seconds, process time from 0.686 to 0.673 seconds and peak RSS
from 279.9 to 276.1 MiB. Load the grid and the three transit graphs
from a file and from memory. All four saved outputs matched their
input bytes on both reads.

Use the [cold inventory check](#compact-street-geometry) for two
independent series of ten process pairs per graph. The second series
follows. Loading X reduced the median peak by 15.5 MiB in both
series. On all three transit inputs the change in either direction
stayed under 0.2 MiB. Absolute timings varied, in particular on X
where the first series took 74.1 → 65.2 ms.

| File | CPU ms | Elapsed ms | Peak MiB | Launch to first reply ms |
| --- | ---: | ---: | ---: | ---: |
| X | 29.63 → 26.45 | 31.65 → 28.37 | 134.56 → 119.05 | 30.25 → 27.08 |
| A | 22.82 → 22.68 | 24.27 → 24.15 | 68.45 → 68.38 | 22.59 → 22.49 |
| B | 78.52 → 78.17 | 80.42 → 80.08 | 243.32 → 243.35 | 72.58 → 72.81 |
| C | 97.69 → 97.67 | 99.05 → 99.00 | 265.96 → 265.86 | 92.25 → 92.45 |

Repeat the [HTTP comparison](#detect-performance-regressions) with
24 requests, one initial pass, four warm passes and six alternating
pairs per client count. Use mixed speeds on the grid (X) and fixed
speeds on A, B and C. All 11,520 responses matched. The resident
peak covers the entire server process. Elapsed time in the table
covers just the 96 warm requests.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| X | 1 | 0.035 → 0.032 | 136.8 → 121.2 | 0.010 → 0.009 | 0.10 → 0.09 | 0.12 → 0.12 |
| X | 4 | 0.036 → 0.033 | 136.9 → 121.4 | 0.007 → 0.007 | 0.25 → 0.25 | 0.44 → 0.44 |
| A | 1 | 0.336 → 0.338 | 76.8 → 76.9 | 0.192 → 0.193 | 1.07 → 1.07 | 6.29 → 6.27 |
| A | 4 | 0.807 → 0.886 | 93.5 → 93.1 | 0.158 → 0.173 | 4.69 → 5.18 | 24.18 → 26.65 |
| B | 1 | 1.089 → 1.094 | 256.7 → 256.8 | 0.787 → 0.795 | 8.01 → 8.00 | 13.09 → 13.13 |
| B | 4 | 1.513 → 1.526 | 267.5 → 269.1 | 0.302 → 0.307 | 11.66 → 11.71 | 18.51 → 19.71 |
| C | 1 | 0.950 → 0.934 | 273.9 → 273.9 | 0.190 → 0.188 | 1.18 → 1.14 | 4.77 → 4.67 |
| C | 4 | 1.153 → 1.150 | 280.8 → 281.1 | 0.097 → 0.096 | 3.51 → 3.47 | 8.90 → 9.00 |

On X, launch to listening fell from 30.5 to 27.3 ms with one
client and 30.7 to 27.4 ms with four. The four-client p95 rose on
all three transit inputs. Repeat A and B in reversed binary order
to check the two largest increases. A's four-client p95 rose from
18.45 to 18.85 ms and B's from 18.58 to 18.63 ms, much smaller
changes than the first run. All 5,760 responses matched. In the
separate [native comparison](#compare-native-journeys) with four
pairs per graph and three passes, p95 changed by +0.067, +0.054
and −0.018 ms on A, B and C. This change addresses the memory
peak on reload. It leaves the general tail latency target open.

## Change walking policy without reindexing vehicles

On 29 December 2026 compare `a582c6b` with the [split service
index](../crates/kernel/src/options/search/index.rs). Use the
[same host and saved files](#compare-compact-journey-rows).
The HTTP release executables occupy 9,187,536 and 9,185,216
bytes. Exclude compilation. Use [the mixed and fixed workloads](#concurrent-requests-across-networks)
with four pairs per graph and client count. Alternate process order
[within each client count](#control-for-http-run-order). Each process
serves 24 initial requests followed by 96 timed requests. Report the
median process CPU and peak RSS and the warm elapsed time and latencies.

In a separate instrumented pass, each series of 24 mixed requests
used to build 24 vehicle indexes. All three graphs now build one.
Recompute the incoming transfer rows on every policy change.
The fixed series builds one index and one set of incoming transfers
in either version. All route responses matched. The extra heap
allocation for the shared vehicle data costs 128 payload bytes on
this host. Index payloads are 936,297, 5,809,604 and 2,717,287
bytes on A, B and C, excluding destination stores. The 16 MiB
retention limit is unchanged.

### Alternating walking speeds

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 1.324 → 0.486 | 77.4 → 78.3 | 0.993 → 0.300 | 9.07 → 1.66 | 15.80 → 9.04 |
| A | 4 | 2.560 → 1.170 | 99.4 → 98.5 | 0.547 → 0.234 | 20.80 → 8.21 | 41.64 → 28.62 |
| B | 1 | 3.035 → 1.422 | 261.9 → 259.4 | 2.340 → 1.044 | 23.85 → 10.38 | 32.41 → 19.27 |
| B | 4 | 4.690 → 2.149 | 287.7 → 283.1 | 1.008 → 0.442 | 41.91 → 17.80 | 58.56 → 26.47 |
| C | 1 | 4.338 → 3.623 | 278.1 → 277.7 | 3.104 → 2.502 | 12.57 → 7.12 | 112.74 → 103.19 |
| C | 4 | 4.336 → 3.426 | 294.8 → 288.6 | 1.974 → 1.761 | 23.97 → 16.17 | 314.92 → 282.36 |

Across the six groups CPU fell 16–63% and every warm p95 fell.
Peak RSS rose by 0.9 MiB on A with one client and fell in the other
five cases. On C the nearest useful boarding platform can change
with speed. Finding the actual walk still costs more than keeping
the optimistic transfer bounds.

### Fixed walking speed

Use the same 24 pairs at one speed. This exercises the complete
index hit path. Changes in this table include process variability.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.340 → 0.339 | 76.9 → 77.0 | 0.194 → 0.194 | 1.07 → 1.07 | 6.29 → 6.28 |
| A | 4 | 0.882 → 0.862 | 95.4 → 93.4 | 0.174 → 0.167 | 5.19 → 5.22 | 26.44 → 24.92 |
| B | 1 | 1.125 → 1.116 | 256.9 → 256.8 | 0.808 → 0.812 | 8.23 → 8.24 | 13.45 → 13.65 |
| B | 4 | 1.496 → 1.561 | 268.0 → 269.1 | 0.299 → 0.312 | 11.61 → 11.97 | 18.51 → 19.50 |
| C | 1 | 0.943 → 0.934 | 273.9 → 274.0 | 0.190 → 0.189 | 1.15 → 1.15 | 4.68 → 4.70 |
| C | 4 | 1.153 → 1.161 | 281.3 → 280.9 | 0.099 → 0.097 | 3.58 → 3.51 | 9.03 → 8.80 |

Across both workloads all 11,520 responses matched. At fixed speed
the largest regression was on B with four clients, with 4.3% more
CPU and 0.99 ms higher p95. The separate [native comparison](#compare-native-journeys)
used 96 pairs per network, three passes and four process pairs.
CPU changed by less than 2% on each network and warm p95 fell
from 1.63 to 1.61 ms on A, 9.11 to 8.52 ms on B and 2.84 to
2.59 ms on C. The native run does not measure contention between
HTTP clients.

## Pack incoming transfer rows

Compare `757f7ec` with the [two-pass transfer index](../crates/kernel/src/options/bounds/transfers.rs)
on the [same workloads and host](#change-walking-policy-without-reindexing-vehicles).
The previous index allocated one vector per stop. Count each
eligible link before allocating a single array. Include both ends
of every nonempty row, isolated stops and repeated links in the
[directed order check](../crates/kernel/src/options/bounds/transfers.rs).
The admission decision uses millimetres. A distance one millimetre
over the limit still fails if both times round to the same second.

In separate instrumented runs, record the entire service index
payload at each publication. The mixed and fixed workloads used the
same link counts. Each new incoming table needs eight bytes per link
and one machine word per stop plus a final offset on this host.
These sizes exclude the destination store, allocator metadata and
in-flight readers.

| Graph | Directed links | Offsets | Link bytes | Offset bytes | Combined bytes | Whole index, bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 44,332 | 2,901 | 354,656 | 23,208 | 377,864 | 936,297 → 742,641 |
| B | 181,521 | 23,214 | 1,452,168 | 185,712 | 1,637,880 | 5,809,604 → 4,814,020 |
| C | 122,899 | 10,321 | 983,192 | 82,568 | 1,065,760 | 2,717,287 → 2,136,423 |

Count both arrays directly and check the number of offsets against
the [stop inventory](reference-checks.md#stop-and-line-inventories)
plus one. A previous correction to the byte totals also subtracted
16 links in error. The extra 16 bytes in the [reverse table](#count-remaining-boardings)
are a slice descriptor. They do not represent 16 more stops. Whole
index totals are unchanged.

Use four alternating process pairs per graph and client count.
The two HTTP executables occupy 9,185,216 and 9,185,888 bytes.
All 11,520 responses matched across both workloads.

### Mixed speeds with packed rows

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.445 → 0.417 | 78.2 → 77.4 | 0.280 → 0.253 | 1.55 → 1.29 | 8.52 → 8.22 |
| A | 4 | 1.306 → 1.208 | 97.8 → 95.7 | 0.256 → 0.244 | 8.46 → 8.23 | 29.62 → 30.31 |
| B | 1 | 1.453 → 1.212 | 259.2 → 258.2 | 1.077 → 0.884 | 10.66 → 8.68 | 19.45 → 17.22 |
| B | 4 | 2.056 → 1.779 | 283.9 → 273.3 | 0.442 → 0.362 | 17.70 → 13.43 | 26.15 → 23.53 |
| C | 1 | 3.622 → 3.523 | 277.6 → 277.0 | 2.514 → 2.423 | 7.23 → 6.40 | 103.58 → 101.88 |
| C | 4 | 3.442 → 3.361 | 289.1 → 284.7 | 1.839 → 1.841 | 16.93 → 17.05 | 307.33 → 374.68 |

### Fixed speed with packed rows

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.354 → 0.363 | 76.9 → 76.8 | 0.205 → 0.208 | 1.13 → 1.15 | 6.75 → 6.78 |
| A | 4 | 0.876 → 0.892 | 93.7 → 92.6 | 0.170 → 0.174 | 5.01 → 5.29 | 26.26 → 26.31 |
| B | 1 | 1.082 → 1.100 | 256.8 → 255.8 | 0.776 → 0.794 | 7.96 → 8.12 | 13.03 → 13.13 |
| B | 4 | 1.484 → 1.547 | 267.3 → 267.5 | 0.295 → 0.311 | 11.44 → 11.84 | 18.32 → 19.39 |
| C | 1 | 0.954 → 0.925 | 274.0 → 274.1 | 0.191 → 0.185 | 1.16 → 1.13 | 4.77 → 4.56 |
| C | 4 | 1.145 → 1.161 | 281.1 → 282.4 | 0.096 → 0.097 | 3.45 → 3.45 | 8.71 → 8.93 |

With changing speeds, CPU fell 2–17% and peak RSS fell 0.6–10.6 MiB.
Four-client p95 increased by 0.69 ms on A and 67.35 ms on C. At
fixed speed the largest increase in CPU and p95 was on B with four
clients, at 4.2% and 1.07 ms. The index is reused in this case.
These tests do not isolate queuing for a cold station transfer.

Repeat the [native comparison](#compare-native-journeys) with 96 pairs
per graph, three passes and four process pairs. Warm p95 changed from
1.608 to 1.642 ms on A, 8.574 to 8.452 ms on B and 2.561 to 2.492 ms
on C. Peak RSS fell by 0.2–0.6 MiB. This measures one client.

## Retain recent station clocks

On 29 December 2026 compare `87f9a59` with the [bounded clock
history](../crates/kernel/src/transit/speed/history.rs) on the
[same host and saved graphs](#compare-compact-journey-rows).
The HTTP release executables occupy 9,185,888 and 9,188,016 bytes.
Exclude compilation. Use the same [mixed and fixed series](#change-walking-policy-without-reindexing-vehicles)
with 24 initial requests followed by 96 timed requests. Keep one
client count fixed while alternating executable order. Use four pairs
on A and B and six on C.

### Count exact station searches

Use separate instrumented binaries on C. Replay the 24 requests
three times in one stream. At destruction of each table, count all
slots holding a completed row, including empty rows. The totals
measure work across all tables created during the 72 requests. They
exclude the lower bounds shared by all clocks. All replies matched.

| Series | Tables built | Rows completed | Total bytes of completed rows |
| --- | ---: | ---: | ---: |
| Three speeds | 72 → 3 | 4,860 → 1,309 | 834,744 → 212,264 |
| Fixed speed | 1 → 1 | 898 → 898 | 132,600 → 132,600 |

At the end of the mixed replay, each table used 112,608 bytes for
4,692 slots. The two older tables held 87,264 and 77,960 bytes of
completed rows, bringing the history to 390,440 bytes of its 512 KiB
allowance. The current table held 47,040 bytes of rows. These totals
exclude allocator metadata and active readers. The [limit tests](../crates/kernel/src/transit/speed/history.rs)
also fill a table after a newer clock becomes current.

### Start each server and verify the first pass

Use medians of the time until the port is ready and of the serial
pass that establishes the answers. The client count sets the worker
limit for that process. The initial requests run one at a time even
when four workers are allowed.

| Graph and series | Clients | Startup ms | Initial 24 ms |
| --- | ---: | ---: | ---: |
| A mixed | 1 | 23.0 → 23.1 | 150.5 → 151.0 |
| A mixed | 4 | 33.7 → 34.1 | 214.4 → 222.5 |
| B mixed | 1 | 90.8 → 85.3 | 304.9 → 280.0 |
| B mixed | 4 | 128.9 → 127.1 | 348.1 → 359.7 |
| C mixed | 1 | 107.1 → 107.6 | 1002.4 → 855.1 |
| C mixed | 4 | 122.3 → 126.7 | 1031.7 → 899.9 |
| A fixed | 1 | 25.7 → 25.6 | 156.3 → 156.4 |
| A fixed | 4 | 36.4 → 37.3 | 214.0 → 208.3 |
| B fixed | 1 | 86.7 → 84.0 | 260.9 → 249.9 |
| B fixed | 4 | 96.5 → 106.2 | 239.6 → 284.5 |
| C fixed | 1 | 110.2 → 107.1 | 667.2 → 662.0 |
| C fixed | 4 | 124.7 → 125.4 | 705.8 → 704.8 |

### Switch between three station clocks

The tables below use whole-process CPU and peak RSS. Elapsed time and
latencies refer to the 96 subsequent requests. All 13,440 responses
matched, including the initial passes and the fixed-speed control.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.409 → 0.410 | 77.4 → 77.4 | 0.252 → 0.252 | 1.27 → 1.28 | 8.10 → 8.03 |
| A | 4 | 1.040 → 1.030 | 96.1 → 96.4 | 0.213 → 0.207 | 7.34 → 6.85 | 26.33 → 26.33 |
| B | 1 | 1.267 → 1.223 | 258.2 → 258.1 | 0.906 → 0.894 | 8.91 → 8.75 | 17.71 → 17.56 |
| B | 4 | 1.737 → 1.792 | 275.4 → 273.5 | 0.355 → 0.366 | 13.43 → 13.77 | 21.71 → 22.28 |
| C | 1 | 3.522 → 1.253 | 276.9 → 277.0 | 2.429 → 0.311 | 6.52 → 2.98 | 102.65 → 6.19 |
| C | 4 | 3.348 → 1.511 | 285.4 → 293.1 | 1.807 → 0.143 | 16.80 → 5.01 | 346.87 → 10.23 |

On C the four-client p95 fell from 347 to 10 ms and CPU fell 55%.
Peak RSS rose by 7.7 MiB. The retained rows account for less than
0.4 MiB. An RSS difference also includes concurrent searches, temporary
arrays and allocator behaviour. In a separate four-client replay
both versions peaked at five live incoming transfer arrays consuming
5,328,800 bytes. The two processes built 108 and 100 arrays in total.
With one client each built 120 and held at most two at once. A fixed
clock used one in all four controls. Thus the number of simultaneous
incoming arrays did not explain the extra RSS in this comparison.

On B four clients used 3.2% more CPU
and p95 rose by 0.57 ms. A changed little.

### Keep the station clock fixed

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.388 → 0.384 | 76.8 → 76.7 | 0.224 → 0.220 | 1.21 → 1.20 | 7.40 → 7.26 |
| A | 4 | 0.896 → 0.894 | 93.0 → 94.2 | 0.173 → 0.175 | 5.10 → 5.40 | 26.45 → 27.73 |
| B | 1 | 1.096 → 1.082 | 255.7 → 255.7 | 0.791 → 0.780 | 8.04 → 7.90 | 13.17 → 13.10 |
| B | 4 | 1.222 → 1.418 | 268.5 → 268.7 | 0.265 → 0.286 | 9.49 → 10.86 | 16.03 → 18.35 |
| C | 1 | 0.943 → 0.938 | 274.2 → 274.1 | 0.188 → 0.188 | 1.14 → 1.13 | 4.65 → 4.69 |
| C | 4 | 1.158 → 1.161 | 280.8 → 281.0 | 0.096 → 0.097 | 3.37 → 3.59 | 9.00 → 9.03 |

The [native comparison](#compare-native-journeys) with 96 pairs per
graph, three passes and four process pairs gave warm p95 of 1.696 →
1.674 ms on A, 8.527 → 8.519 ms on B and 2.457 → 2.448 ms on C. CPU
rose 3% on A. Peak RSS stayed within 0.1 MiB. On C the separate
[120-pair series](#time-limited-pedestrian-access) at one speed matched
on 2,400 replies across five pairs for each series. Warm p95 increased
from 19.52 to 19.70 ms for new locations and 10.61 to 10.99 ms for
repeated locations. Peak RSS changed by at most 0.3 MiB.

### Repeat with executable order reversed

The fixed series on B first showed a 16% CPU increase with four
clients. Repeat B with six more process pairs and C at alternating
speeds with four more. Swap which binary runs first in the initial
pair. Keep the table in the original order, from `87f9a59` to the
version with the history. All 4,800 replies matched.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B | 1 | 1.071 → 1.089 | 255.8 → 255.6 | 0.777 → 0.782 | 7.98 → 8.01 | 13.08 → 13.17 |
| B | 4 | 1.498 → 1.483 | 268.7 → 268.7 | 0.302 → 0.296 | 11.63 → 11.47 | 18.93 → 18.32 |
| C | 1 | 3.538 → 1.234 | 276.9 → 277.0 | 2.442 → 0.305 | 6.49 → 2.93 | 102.74 → 6.07 |
| C | 4 | 3.301 → 1.475 | 285.3 → 292.4 | 1.724 → 0.138 | 15.40 → 4.71 | 355.11 → 9.97 |

On B the four-client CPU increase did not repeat. On C the change
in p95 and the extra 7.1 MiB at peak did. Check how often the incoming
distances can be shared across clock changes before adding a second
workspace or raising the history limit.

## Share distance arrays

On 29 December 2026 compare `f142f44` with the [incoming distance
array](../crates/kernel/src/options/bounds/transfers.rs). Use the
[same host and saved networks](#compare-compact-journey-rows) and
the [same two series](#retain-recent-station-clocks). The HTTP release
executables occupy 9,188,016 and 9,190,400 bytes. Exclude compilation.
Alternate process order within each client count over four pairs.
Report median whole-process CPU and peak RSS and warm elapsed time,
median and p95 over 96 requests after the serial pass of 24.

The [boundary case](../crates/kernel/src/options/bounds/transfers.rs)
has walks of 42,999 and 43,001 mm. A request at 1,000 mm/s with a
42,999 mm allowance admits just the first. At 1,500 mm/s with a
43,000 mm allowance it still admits one. The bound changes from 42
to 28 seconds. The next millimetre admits the second link, even
though the two times now round down to the same second. Rebuild
the array at that point. Each policy gets new destination bounds.

### Alternating rates

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.410 → 0.402 | 77.3 → 77.3 | 0.251 → 0.245 | 1.28 → 1.21 | 8.09 → 8.07 |
| A | 4 | 1.113 → 1.049 | 96.5 → 95.9 | 0.225 → 0.210 | 7.53 → 7.15 | 28.47 → 26.93 |
| B | 1 | 1.225 → 1.143 | 258.1 → 256.5 | 0.893 → 0.828 | 8.82 → 8.12 | 17.47 → 16.54 |
| B | 4 | 1.731 → 1.710 | 273.3 → 269.2 | 0.352 → 0.348 | 13.12 → 13.15 | 21.55 → 21.49 |
| C | 1 | 1.286 → 1.202 | 277.0 → 276.9 | 0.325 → 0.269 | 3.09 → 2.58 | 6.69 → 5.91 |
| C | 4 | 1.550 → 1.489 | 292.4 → 289.4 | 0.143 → 0.126 | 5.10 → 4.36 | 10.35 → 9.09 |

### Unchanged rate

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.395 → 0.399 | 76.7 → 76.5 | 0.226 → 0.228 | 1.22 → 1.25 | 7.42 → 7.47 |
| A | 4 | 0.894 → 0.916 | 95.4 → 93.4 | 0.173 → 0.178 | 5.30 → 5.23 | 26.58 → 28.46 |
| B | 1 | 1.091 → 1.078 | 255.6 → 255.5 | 0.786 → 0.785 | 7.94 → 7.99 | 13.29 → 12.99 |
| B | 4 | 1.479 → 1.541 | 267.4 → 268.3 | 0.296 → 0.312 | 11.43 → 11.83 | 18.21 → 19.87 |
| C | 1 | 0.953 → 0.924 | 274.0 → 274.0 | 0.189 → 0.187 | 1.14 → 1.15 | 4.74 → 4.70 |
| C | 4 | 1.148 → 1.166 | 281.9 → 282.6 | 0.098 → 0.100 | 3.41 → 3.51 | 9.03 → 9.20 |

All 11,520 responses matched. With changing rates CPU fell in all
six groups. Four workers used 0.6–4.1 MiB less at peak. On C the
3 MiB saving recovered part of the [increase after retaining station
rows](#switch-between-three-station-clocks). At a fixed rate with four
clients p95 rose on all three graphs, by 0.17–1.88 ms. The division
now happens when reading an incoming link.

On the [native journey panel](#compare-native-journeys) with 96 pairs
per graph, three passes and four process pairs CPU rose by 1.6–2.0%.
Warm p95 changed from 1.628 to 1.630 ms on A, 9.890 to 9.032 ms on B
and 2.510 to 2.546 ms on C. Peak RSS fell by 0.1–0.2 MiB.
The additional 120-pair series on B (five process pairs for each
series, 2,400 replies) changed warm p95 from 13.20 to 12.94 ms with
new locations and 11.35 to 11.46 ms with repeated locations. Each
used at most 1% more CPU.

In separate instrumented HTTP runs, all twelve groups built one
incoming array per server. The first 24 requests were serial. With
four clients at alternating rates on C the [previous five live
arrays](#switch-between-three-station-clocks) became one, reducing
the peak live array payload from 5,328,800 to 1,065,760 bytes.
Workers may still build different arrays if they start together
before publication, switch timetables or cross a distance cutoff.
A request can also use its own exact station row when the shared
lower bound budget runs out. The [budget tests](../crates/kernel/src/transit/speed/tests.rs)
force that case.

## Count boardings by stop

On 29 December 2026 compare `fb98b22` with the [boarding
queue](../crates/kernel/src/options/bounds/boardings.rs) on the
[same host and saved networks](#compare-compact-journey-rows).
The static minimum counts every boarding as one. A transfer walk
or a change of trip on the same vehicle costs zero. Unreachable
stops stay distinct from stops requiring no boarding.

Run the [expanded vehicle graph](../crates/kernel/src/options/bounds.rs)
with the previous Dijkstra boarding criterion as a control. Compare
the values off the vehicle and immediately before boarding at every
stop. The test uses 96 combinations on each of eight two-feed graphs,
with service and pattern masks, directed walks, missing destinations,
loops, through vehicles, frequencies and limits of zero to four rides.
All 768 cases matched. This checks the relaxed boarding lower bound.
The final journey still has to satisfy passenger and timetable rules.

### Scratch and native journeys

For each of 120 new pairs per graph, count calls that actually need
static boarding bounds and have egress stops. Each queue entry is a
32-bit stop, each pattern stores a 32-bit position and the continuation
stack holds pairs of 32-bit indices. Record the maximum sum of these
three capacities per call. Free the Dijkstra queue and distance array
before allocating them. The previous boarding search reused both.
The result arrays are common to both methods.

| Graph | Calls | Patterns | Stops | Most stops queued | Most pickups examined | Longest continuation stack | Peak scratch bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 51 | 386 | 2,900 | 2,616 | 6,020 | 0 | 17,928 |
| B | 59 | 2,741 | 23,213 | 14,873 | 66,968 | 0 | 76,500 |
| C | 60 | 1,191 | 10,320 | 7,281 | 19,395 | 9 | 37,660 |

Use uninstrumented [native journeys](#compare-native-journeys)
with five process pairs, 96 requests per graph and three passes.
Release executables with HTTP support occupy 9,190,400 and 9,204,960
bytes. Exclude compilation. Measure CPU, elapsed time and peak RSS
over a whole process. Separate startup through the first reply from
the median and p95 of the replays.

| Graph | CPU s | Elapsed s | Peak MiB | First ms | Median ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.423 → 0.381 | 0.444 → 0.409 | 75.0 → 75.1 | 33.9 → 34.5 | 0.717 → 0.681 | 1.658 → 1.456 |
| B | 2.134 → 1.937 | 2.199 → 1.997 | 255.1 → 255.0 | 111.4 → 111.1 | 7.098 → 6.334 | 8.923 → 8.176 |
| C | 0.516 → 0.494 | 0.540 → 0.518 | 270.5 → 270.4 | 120.7 → 121.4 | 0.729 → 0.740 | 2.524 → 2.265 |

### HTTP and the combined change

Compare at fixed speed with `fb98b22` first. Use four pairs of
processes per group, alternating order within each client count.
Report warm statistics over 96 requests after the serial pass of
24. Each group uses process CPU and peak RSS including startup.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.340 → 0.340 | 76.5 → 76.7 | 0.195 → 0.194 | 1.08 → 1.02 | 6.31 → 6.37 |
| A | 4 | 0.940 → 0.893 | 93.9 → 93.4 | 0.184 → 0.173 | 5.66 → 5.18 | 27.99 → 26.05 |
| B | 1 | 1.096 → 1.021 | 255.7 → 255.6 | 0.789 → 0.733 | 8.08 → 7.24 | 13.11 → 13.14 |
| B | 4 | 1.514 → 1.473 | 267.9 → 265.7 | 0.302 → 0.293 | 11.63 → 11.12 | 18.45 → 19.54 |
| C | 1 | 1.008 → 0.928 | 273.9 → 273.8 | 0.193 → 0.186 | 1.19 → 1.21 | 4.98 → 4.61 |
| C | 4 | 1.158 → 1.163 | 280.7 → 282.9 | 0.097 → 0.097 | 3.63 → 3.35 | 8.89 → 9.09 |

Then compare both [distance sharing](#share-distance-arrays) and the
boarding queue with `f142f44`. Use six pairs per group. With three
alternating rates the result was as follows.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.415 → 0.400 | 77.3 → 77.4 | 0.256 → 0.242 | 1.29 → 1.13 | 8.16 → 8.07 |
| A | 4 | 1.039 → 1.012 | 96.2 → 95.7 | 0.212 → 0.203 | 7.27 → 6.94 | 26.92 → 25.59 |
| B | 1 | 1.237 → 1.094 | 258.1 → 256.4 | 0.893 → 0.788 | 8.74 → 7.51 | 17.61 → 17.11 |
| B | 4 | 1.730 → 1.605 | 273.4 → 269.8 | 0.352 → 0.322 | 13.41 → 11.77 | 21.61 → 20.67 |
| C | 1 | 1.268 → 1.186 | 277.0 → 276.7 | 0.312 → 0.254 | 3.00 → 2.29 | 6.36 → 5.60 |
| C | 4 | 1.514 → 1.445 | 293.0 → 289.2 | 0.140 → 0.121 | 5.04 → 4.07 | 9.93 → 9.22 |

Repeat the combined comparison at one rate.

| Graph | Clients | CPU s | Peak MiB | Warm elapsed s | Warm median ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.401 → 0.400 | 76.7 → 76.7 | 0.228 → 0.229 | 1.24 → 1.21 | 7.55 → 7.55 |
| A | 4 | 0.851 → 0.874 | 93.1 → 93.5 | 0.167 → 0.171 | 4.87 → 5.06 | 25.56 → 26.12 |
| B | 1 | 1.099 → 1.029 | 255.6 → 255.6 | 0.792 → 0.739 | 8.00 → 7.23 | 13.27 → 13.03 |
| B | 4 | 1.489 → 1.438 | 268.8 → 265.4 | 0.298 → 0.287 | 11.49 → 11.06 | 18.46 → 18.51 |
| C | 1 | 0.978 → 1.025 | 274.1 → 273.9 | 0.191 → 0.204 | 1.18 → 1.29 | 4.63 → 5.17 |
| C | 4 | 1.162 → 1.206 | 280.7 → 280.3 | 0.097 → 0.097 | 3.46 → 3.51 | 9.05 → 8.99 |

All 23,040 replies matched. The queue alone brought four-client p95
down on A but raised it on B and C. Comparing the combined change at
mixed rates, CPU, median and p95 fell in all groups. Four clients used
0.5–3.8 MiB less at peak. At a fixed rate B used less CPU. The largest
increase in CPU was on C with one client (4.8%). Four-client p95 at
a fixed rate rose 0.56 ms on A and 0.05 ms on B.

### New and recurring locations

Run [the 120-pair series](#time-limited-pedestrian-access) with five
alternating process pairs for each series, comparing with `fb98b22`.
Report process CPU, elapsed time, peak RSS and median and p95 on
requests after the first. Separate the time to the first inventory
reply and the first route. All 7,200 replies matched.

| Group | CPU s | Wall s | Peak MiB | Median ms | p95 ms | Load ms | First route ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A new | 0.531 → 0.499 | 0.540 → 0.507 | 74.4 → 74.8 | 3.64 → 3.41 | 8.12 → 7.74 | 27.6 → 27.0 | 14.0 → 14.3 |
| B new | 1.129 → 1.054 | 1.151 → 1.075 | 254.1 → 254.2 | 8.12 → 7.21 | 13.05 → 12.65 | 87.8 → 87.1 | 23.2 → 22.4 |
| C new | 1.268 → 1.307 | 1.280 → 1.318 | 275.9 → 275.2 | 4.37 → 4.11 | 19.61 → 19.68 | 108.2 → 110.6 | 341.9 → 344.4 |
| A repeated | 0.228 → 0.229 | 0.237 → 0.237 | 73.8 → 74.0 | 0.82 → 0.82 | 4.80 → 4.54 | 26.4 → 26.8 | 13.0 → 14.2 |
| B repeated | 0.996 → 0.954 | 1.013 → 0.970 | 254.0 → 253.9 | 6.91 → 6.27 | 11.51 → 10.92 | 86.0 → 87.5 | 23.4 → 22.2 |
| C repeated | 0.910 → 0.903 | 0.922 → 0.914 | 275.6 → 273.8 | 0.85 → 0.84 | 10.95 → 10.75 | 108.4 → 110.2 | 343.3 → 345.0 |

### Enforce pedestrian direction at import

Use the [three build inputs](#build-with-pedestrian-boundaries), the
standard profile and default area policy on 29 December 2026. Compare
the builder in `1504245` with only the [new direction rules](stations.md#check-the-direction-of-a-moving-stairway).
Alternate process order in four pairs per extract. Medians include
parsing, graph preparation and writing the output file. Consecutive
builds produced the same bytes within each group.

| Graph | CPU s | Wall s | Peak MiB | Graph bytes |
| --- | ---: | ---: | ---: | ---: |
| A | 3.26 → 3.11 | 3.27 → 3.26 | 257.88 → 257.58 | 52,443,264 → 52,443,152 |
| B | 7.87 → 7.90 | 7.90 → 7.93 | 706.82 → 715.84 | 176,481,608 → 176,481,648 |
| C | 16.60 → 16.42 | 16.64 → 16.45 | 1,044.34 → 1,044.68 | 226,560,736 → 226,560,856 |

Treat the 9 MiB increase on B as a measured build peak. The direction
rules add no graph columns. Street connectivity and permanent vertex
splits can change.

Read the raw OSM tags separately and group the compiled street lengths
by way, direction and mode before and after the change. Of 533 ways
tagged `conveying=forward` or `backward` on steps and footways, 30
already lacked walking access in the opposite direction. All 503
others lost that direction, across 522 segments. No forbidden segment
remained. No way gained walking length. Changes to component pruning
also reduced walkable length in 37 other directed groups. Car lengths
matched. Two directed bicycle lengths changed on A.

Repeat the [120 requests per graph](#time-limited-pedestrian-access)
with estimates allowed. Reachability matched in all 360. On B three
arrivals shifted by −27, −19 and +1 seconds. One trip gained a boarding.
The 192 [entrance and address requests](reference-checks.md#check-the-order-of-entrance-linking)
on C stayed identical. These samples rarely touch a moving walkway.

To target the change, use each previously walkable segment's endpoints
in both orders. Limit the connector to one metre and use 1 m/s with
turns. With only the permission change, 71 of the 522 permitted
directions lost a result. In every case at least one endpoint had moved
outside the connector limit. The two-way projection rule excluded
the one-way segment entirely.

### Project to a one-way landing

On 29 December 2026 compare `aed3523` with the
[endpoint linker](../crates/kernel/src/street/link.rs) on the same
host and sources as the [permission test](#enforce-pedestrian-direction-at-import).
Use the same one-metre connector limit and both clock directions.
Distinguish two different populations.

- Of the 522 previously walkable graph segments, 396 had a journey at
  the test radius before the direction correction. Declaring the true
  direction alone lost 71 of the 396. Using the end vertices recovered
  52. Two of the remaining 19 came from a permanent split inside a
  mapped way. A stop link no longer cuts that one-way segment.
- Read the first and last nodes of each of the 533 ways directly from
  OSM. This includes ways already excluded from projections or
  walking. The original graph gave a walk in the permitted direction
  on 377 pairs. Correcting permissions alone gave 313. Adding landings
  gave 360. On all 17 remaining losses, component pruning removed
  some or all of the permitted walking length. Departure and deadline
  queries agreed on every elapsed time and missing result.

| Network | Source ways | Original journeys | Direction only | With landings |
| --- | ---: | ---: | ---: | ---: |
| A | 338 | 284 | 236 | 270 |
| B | 117 | 21 | 10 | 21 |
| C | 78 | 72 | 67 | 69 |

The counts measure whole journeys. A nearby link or another street
may supply a walk in the opposite direction. The separate permission
audit still found no traversal flag open against the declared direction.
The 360 general requests and 192 address and entrance replies matched
the direction-only build, including the three changed arrivals on B.

Isolate query cost on the same saved graphs. Five alternating pairs
of processes each served 120 new or repeated requests per graph.
All 7,200 replies matched. The first request follows a graph information
request. The warm p95 excludes the first route. Each column reports
the median of the five runs. These files predate the direction change,
so the test covers ordinary overhead and existing one-way footpaths.

| Input | CPU s | Wall s | Peak MiB | Warm p50 ms | Warm p95 ms | Load ms | First route ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A new | 0.497 → 0.501 | 0.506 → 0.509 | 74.8 → 74.6 | 3.42 → 3.45 | 7.68 → 7.64 | 26.7 → 26.1 | 13.0 → 13.1 |
| B new | 1.052 → 1.070 | 1.074 → 1.092 | 254.3 → 254.1 | 7.30 → 7.39 | 12.64 → 12.71 | 84.1 → 83.7 | 21.7 → 22.9 |
| C new | 1.252 → 1.254 | 1.265 → 1.266 | 275.2 → 275.2 | 4.12 → 4.06 | 19.23 → 19.32 | 109.2 → 106.8 | 341.1 → 345.6 |
| A repeated | 0.229 → 0.229 | 0.238 → 0.238 | 74.1 → 74.1 | 0.82 → 0.84 | 4.41 → 4.57 | 27.0 → 26.3 | 13.0 → 13.4 |
| B repeated | 0.951 → 0.953 | 0.968 → 0.971 | 254.0 → 254.0 | 6.24 → 6.26 | 11.17 → 11.12 | 88.2 → 87.2 | 23.0 → 23.5 |
| C repeated | 0.895 → 0.895 | 0.906 → 0.906 | 273.8 → 273.9 | 0.86 → 0.86 | 10.74 → 10.69 | 108.4 → 106.7 | 342.0 → 341.7 |

The [HTTP comparison](#http-and-the-combined-change) used the same
fixed-speed requests with six alternating pairs. All 8,640 replies
matched. The largest warm p95 increase was 0.09 ms on C with one
client. Neither panel establishes a speedup.

| Network | Clients | CPU s | Peak MiB | Warm wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.337 → 0.338 | 76.6 → 76.8 | 0.193 → 0.194 | 1.02 → 1.03 | 6.28 → 6.27 |
| A | 4 | 0.868 → 0.849 | 93.5 → 93.7 | 0.168 → 0.165 | 4.98 → 5.12 | 26.43 → 25.35 |
| B | 1 | 1.043 → 1.029 | 255.6 → 255.4 | 0.751 → 0.741 | 7.49 → 7.36 | 13.21 → 13.00 |
| B | 4 | 1.426 → 1.415 | 265.3 → 265.5 | 0.284 → 0.283 | 10.86 → 10.84 | 18.27 → 18.33 |
| C | 1 | 0.937 → 0.936 | 274.1 → 273.9 | 0.185 → 0.187 | 1.17 → 1.19 | 4.56 → 4.65 |
| C | 4 | 1.138 → 1.142 | 280.6 → 280.4 | 0.093 → 0.094 | 3.35 → 3.31 | 9.04 → 8.87 |

### Retain a connected one-way approach

Repeat the [source-node check](#project-to-a-one-way-landing) after
replacing the pedestrian strong component test in `03627c2` with
[weak connectivity](stations.md#keep-a-connected-entrance-or-exit).
On the old rule a platform reached only through an escalator could
belong to a small component even beside a large walkable network.
[Two synthetic chains](../crates/kernel/src/street/build/tests.rs)
and a [one-way branch](../tests/streets/landings.rs) reproduced the
loss before the change. The new pass retains a component of 40 vertices
and removes one of 39. A closed gate still isolates a small group.

Use the original release executable `1504245` and its saved graph
for the baseline. Use the new executable and a fresh graph for the
candidate. Count a result only when both connectors are at most one
metre. With a 20-minute limit, 1 m/s and timed intersections, these
are the results for the 533 original ways in both orders.

| Network | Walks in the declared direction before → after | Return walks before → after | Longer returns |
| --- | ---: | ---: | ---: |
| A | 284 → 284 | 284 → 270 | 267 |
| B | 21 → 21 | 21 → 21 | 18 |
| C | 72 → 72 | 72 → 70 | 64 |

All 17 lost source-node walks returned. Deadlines and departures
agreed in both directions. The original graph had 156 pairs with no
walk within the limits. They stayed unreachable. On the separate
graph-segment panel, two cases share a former split inside a
one-way escalator. That point still has no projection within a metre.

Across 3,302,620 directed way groups, the audit found no remaining
pedestrian permission against an explicit conveyor direction. Outside
the 503 withdrawn directions, allowed pedestrian lengths matched,
including the 37 incidental reductions seen with strong components.
All car lengths matched. Two directed bicycle lengths on A changed.

The bicycle change is one 412.424 m pedestrian ring in both directions.
Its six graph vertices have one external walking connection, via an
escalator. Only entry remains possible there. Bicycle pruning still
requires a return path, including any stretches walked with the bike.
The walking ring remains available.

Of the 377 walks in the declared direction, 375 took the same time.
The 85 s increase on B starts with a 0.845 m projection gap by a
tunnel. The old route crossed two **other** moving stairways against
their direction, over 10.106 m and 2.917 m. Neither crossing remains.
On A the same 10.995 m walk took 12 s instead of 11. The adjacent
1.421 m street projected to 1.411 m at its final vertex. Charging
the residual 10 mm changes the ceiling of a timed walk at 1 m/s.
Track that error separately from island removal.

The 360 general requests kept the same coverage and the same three
arrival changes as the direction-only test. The 192 address and
entrance replies on C stayed identical. For four fresh alternating
build pairs per network, every repeated build matched its own graph
bytes. The columns give process medians, including serialization.

| Network | CPU s | Wall s | Peak MiB | Graph bytes |
| --- | ---: | ---: | ---: | ---: |
| A | 3.26 → 3.24 | 3.28 → 3.26 | 257.66 → 257.71 | 52,443,264 → 52,443,232 |
| B | 7.93 → 7.88 | 7.96 → 7.90 | 710.68 → 711.17 | 176,481,608 → 176,481,648 |
| C | 17.33 → 16.97 | 17.37 → 17.00 | 1,044.45 → 1,041.69 | 226,560,736 → 226,560,736 |

The 9 MiB peak increase seen on B with the direction-only version
did not recur at that size. The final median was up 0.49 MiB on B
and down 2.76 MiB on C. Variation between runs precludes a general
speed claim.

### Time a walk at an exact endpoint

Compare release builds of `bc4920e` and the [millisecond correction](stations.md#walk-from-the-exact-end-of-a-street)
on its identical saved graphs. At an exact street end the approach
in the [previous test](#retain-a-connected-one-way-approach) now
costs 10,995 ms instead of 11,005 ms. At 1 m/s this removes one
second from the rounded walk. Test the previous, exact and next
second and repeat with a 12 mm real connector. A separate
[repeated-point test](../crates/kernel/src/street/p2p/tests.rs)
keeps the intervening length when a way visits its end coordinates
twice.

On the 533 source ways, count each order once. Of 1,066 queries, seven
lost a second and one gained a second. No result or shape was lost.
Departure and deadline clocks agreed. Relative to the original graph
in `1504245`, all 377 previously available walks in the declared
direction remain. Four are a second shorter and the detour by the
tunnel still costs an extra 85 s. All 360 general requests on rebuilt
graphs matched the previous step, as did 192 entrance and ordinary
address requests on C.

Use the original fixed graphs to isolate the clock change. Compare
120 requests on each of three networks with new and repeated points,
station locations, untimed walks, stair costs and changing walking
speeds. Of 2,160 replies, one arrival at a changed speed moved one
second later. Of 810 independently selected cases (seed 182148), one
egress walk dropped from 467 to 466 s. Check all 430 successful
deadline searches by departing at the answer and one second later.

On the [240 archived comparisons](reference-checks.md#journeys-with-opentripplanner),
238 replies matched the previous Viafold version byte for byte.
Both changes were on A. Recheck the affected platforms with
[stop access](protocol.md#walk-to-or-from-stops).

- The walk to one boarding stop rose from 452 to 453 s. A 572 s walk
  to a later stop still caught the same vehicle. This replaced two
  minutes on board with two minutes of walking. Both trip clocks held.
- Another access rose from 739 to 740 s. Its latest departure moved
  one second earlier and the absolute gap against OTP rose from 29 to
  30 s. The vehicles and final arrival were unchanged.

All 109 deadline replays held and the 389 ride checks agreed with
the supplied schedules or templates. The median absolute gaps
on shared trips were unchanged at 32, 69 and 0 s. The correction
does not calibrate the street model to the reference.

For the [fixed-graph comparison](#project-to-a-one-way-landing), keep
the same binaries and serve five alternating pairs of 120 requests per
group. All 7,200 replies matched byte for byte. The 96-request native
panels also matched over four pairs of three passes. Peaks in these
six CLI groups stayed within 0.2 MiB. On B warm p95 increased by
0.03 and 0.09 ms. On A and C it fell by 0.02 to 0.27 ms.

| Input | CPU s | Wall s | Peak MiB | Warm p50 ms | Warm p95 ms | Load ms | First route ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A new | 0.498 → 0.496 | 0.506 → 0.504 | 74.7 → 74.8 | 3.42 → 3.42 | 7.72 → 7.70 | 26.3 → 27.0 | 13.2 → 12.8 |
| B new | 1.059 → 1.072 | 1.081 → 1.094 | 254.2 → 254.2 | 7.31 → 7.32 | 12.71 → 12.74 | 85.6 → 86.4 | 22.2 → 22.8 |
| C new | 1.255 → 1.250 | 1.267 → 1.262 | 275.2 → 275.1 | 4.04 → 4.07 | 19.30 → 19.03 | 109.7 → 112.1 | 342.9 → 341.5 |
| A repeated | 0.227 → 0.228 | 0.235 → 0.236 | 74.0 → 74.2 | 0.82 → 0.82 | 4.60 → 4.57 | 26.5 → 27.6 | 13.0 → 13.0 |
| B repeated | 0.943 → 0.947 | 0.960 → 0.964 | 254.0 → 253.9 | 6.21 → 6.24 | 10.65 → 10.74 | 85.5 → 86.8 | 22.3 → 22.2 |
| C repeated | 0.899 → 0.897 | 0.911 → 0.908 | 273.8 → 274.0 | 0.85 → 0.85 | 10.73 → 10.55 | 109.5 → 111.9 | 342.6 → 341.1 |

With one or four clients, all 8,640 HTTP replies matched over six
alternating pairs. On B four-client p95 grew by 0.60 ms. The same
statistic fell by 1.47 ms on A and rose by 0.17 ms on C.

| Network | Clients | CPU s | Peak MiB | Warm wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.338 → 0.337 | 76.5 → 76.7 | 0.193 → 0.192 | 1.03 → 1.02 | 6.29 → 6.28 |
| A | 4 | 0.907 → 0.833 | 93.1 → 92.4 | 0.176 → 0.165 | 5.40 → 4.92 | 26.82 → 25.35 |
| B | 1 | 1.040 → 1.038 | 255.7 → 255.6 | 0.743 → 0.746 | 7.29 → 7.44 | 13.08 → 13.17 |
| B | 4 | 1.422 → 1.454 | 265.8 → 266.2 | 0.283 → 0.291 | 10.89 → 11.26 | 18.29 → 18.89 |
| C | 1 | 0.931 → 0.930 | 273.9 → 274.0 | 0.185 → 0.185 | 1.15 → 1.16 | 4.61 → 4.56 |
| C | 4 | 1.137 → 1.133 | 280.2 → 280.8 | 0.094 → 0.094 | 3.32 → 3.32 | 8.82 → 8.99 |

Reverse the starting binary on B for six more pairs. With four
clients, p95 went from 23.50 to 21.03 ms and CPU from 1.780 to
1.652 s. With one client, p95 went from 13.01 to 13.79 ms.
The sign changed in both groups. Treat the results as variable.

## Limit the initial boarding choices

The [frequency model](frequency-assignment.md) builds a waiting
strategy at each stop. The last backward round supplies only the first
boarding of a journey. Mark the union of the access platforms for all
origins at the current destination. Skip lines without an eligible
pickup in the set. Scan every later exit and through branch of the
other lines. Earlier rounds still have to serve transfers. See the
[multiple-origin case](../tests/frequency_assignment.rs).

In dense rounds count the options by stop and partition them in place
before sorting each row with the original comparison. This needs eight
bytes per stop plus the access bit set. Use the original full sort
when the two passes over the stop list would exceed `n × floor(log₂ n)`
for `n` options. The [ordering test](../crates/kernel/src/itinerary/options/frequency/order.rs)
compares all ranks after alternating sparse and dense inputs.

We compared release builds with `86917c5` on macOS arm64 with Rust
1.97.1 and Python 3.13. The three format 8 graphs use 52,443,256,
176,487,280 and 226,522,544 bytes on disk. Each pass contained eight
`assign_frequency` requests. Each request assigned 24 fractional
weights to four destinations over a one-hour band, with three rides,
20 minutes per walk, a two-hour trip limit, 3.6 km/h, no initial
margin and a one-minute change margin. Alternate half-headway with
intersection timing and full-headway without it. Rotate between 08:00,
08:15 and 08:30. Every query requests pair rows.

Use [the HTTP comparison](../scripts/compare_http.py) with
`--clients 1 4 --passes 4 --repeats 6`. The table shows medians
before and after. Process CPU and peak RSS include startup, loading,
the serial pass and all replays. Wall time and percentiles cover
the 32 warm requests per process. Every serial and concurrent response
must agree through the summary and terminal frame.

| Network | Clients | CPU s | Peak MiB | Warm wall s | p50 ms | p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 1 | 0.927 → 0.742 | 76.6 → 76.4 | 0.587 → 0.437 | 18.75 → 13.96 | 37.00 → 29.93 |
| A | 4 | 1.047 → 0.908 | 87.3 → 87.1 | 0.215 → 0.182 | 22.94 → 16.43 | 51.03 → 50.13 |
| B | 1 | 1.921 → 1.080 | 262.7 → 254.6 | 1.420 → 0.756 | 30.46 → 20.62 | 74.74 → 36.21 |
| B | 4 | 2.140 → 1.208 | 295.9 → 278.0 | 0.425 → 0.235 | 36.01 → 24.60 | 85.08 → 42.20 |
| C | 1 | 0.681 → 0.476 | 271.8 → 271.3 | 0.406 → 0.243 | 12.24 → 7.01 | 17.16 → 12.20 |
| C | 4 | 0.744 → 0.524 | 287.6 → 278.4 | 0.133 → 0.086 | 14.52 → 8.20 | 20.15 → 14.40 |

With one client the median launch to listening time changed from
23.4 to 23.3 ms, 73.6 to 73.6 ms and 94.9 to 94.4 ms respectively.
The first serial batch took 327 → 290, 448 → 271 and 198 → 155 ms.
This includes warming up the walking tables. The estimated waits
and passenger flows do not depend on sampling seeds.

The bucket sort alone cut median ordering time per request from
2.50 to 1.27, 12.30 to 6.78 and 2.84 to 1.55 ms in four pairs
of separately instrumented CLI processes. After restricting pickups,
peak RSS with four clients on A still rose from 86.8 to 88.1 MiB.
Reserving the maximum number of pickups up front did worse. Instead
[defer the reverse journey index](../crates/kernel/src/options/search/index.rs)
until a clock search needs it, and read demand in place. A service
change still invalidates the vehicle index. The [transition tests](../crates/kernel/src/options/search/index_tests.rs)
check the first clock search and reuse after a change in walking speed.

Both pair orders verified all 5,760 responses across the final two
comparisons. CPU fell by 14–44% in the table. On repeating with
the baseline and candidate interchanged, warm p50 and p95 were lower
again in all six groups. Peak RSS with four clients on A moved in the
other direction, 87.1 → 88.1 MiB. On B and C it fell by 19.6 and
8.7 MiB. These panels share four destinations per batch. For mostly
distinct destinations, the cost of solving another strategy can
dominate the savings.

As a control, compare ordinary clock searches against `160837a`
with [the native route driver](../scripts/compare_routes.py), four
fresh pairs, three passes and 96 requests per graph. All replies
matched. The largest observed p95 increase was 0.075 ms on B.

| Network | CPU s | Wall s | Peak MiB | Launch and first ms | Replay p50 ms | Replay p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0.362 → 0.359 | 0.381 → 0.377 | 75.3 → 75.5 | 30.4 → 30.0 | 0.659 → 0.655 | 1.399 → 1.387 |
| B | 1.723 → 1.724 | 1.779 → 1.780 | 255.1 → 255.0 | 96.3 → 94.6 | 5.603 → 5.602 | 7.281 → 7.356 |
| C | 0.436 → 0.435 | 0.458 → 0.456 | 270.5 → 270.5 | 105.7 → 103.1 | 0.671 → 0.666 | 1.907 → 1.924 |
