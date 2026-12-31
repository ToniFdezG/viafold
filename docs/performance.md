# Read a Viafold performance comparison

[Interactive dashboard](https://tonifdezg.github.io/viafold/) · [All JSON reports](https://github.com/ToniFdezG/viafold/tree/performance-data/runs) · [Workflow runs](https://github.com/ToniFdezG/viafold/actions/workflows/performance.yml) · [Local measurements](measurements.md#detect-performance-regressions) · [Accuracy](accuracy.md)

Select a service, a workload and a run. Compare that commit with its
first parent, the stable release recorded for the run, or a second
copy of the same executable. Each pair uses one machine. The two
variants alternate which goes first. A release entry measures that
tag against its parent and itself.

## Check the answers first

A matrix cell with zero minutes is reachable. A missing cell is
unreachable within the query limits. Two versions can reach the same
number of places but lose different journeys. The panel counts gains,
losses and changes at the same positions. For a route, a changed leg
counts even if the arrival time stays the same.

Each graph has its own [CLI reference](../scripts/performance/workloads.py).
The [interactive CLI](../scripts/performance/stream.py), first HTTP
request, every serial response and all warm responses must match it
byte for byte. The check includes the matrix end record.
A missing frame, failed server or inconsistent replay invalidates the
measurement. A failure never becomes an unreachable trip.

An answer change, graph difference or incomplete comparison suppresses
the relative change and raises a separate check in Actions. The
[archive](../scripts/performance/archive.py) retains the evidence.
Investigate any loss of reachable trips before interpreting the timings.
Agreement across versions does not establish accuracy against a timetable
or another engine. See the [independent checks](reference-checks.md).

## Reproduce the workloads

Both protocols use the [synthetic street grid](../scripts/make_grid.py)
and two timetables on 15 July 2026.

| Service | Timetable | What it exercises |
| --- | --- | --- |
| Scheduled | [480 departures along 32 stops](../scripts/make_schedules.py) | Densely spaced stops and regular trips |
| With frequencies | [Repeated visits, headways and scheduled trips](../scripts/make_timetables.py) | Loops, boarding restrictions and estimated waits |

The [request generator](../scripts/performance/workloads.py) makes 24
requests per workload. The matrix uses eight origins, eleven destinations
and the median over five departure minutes. Frequency service uses
three draws per minute with seed 1729. The two route workloads ask for
departures and arrival deadlines separately. They allow estimated
journeys and include reverse trips. Each search allows five minutes of
walking per leg, two rides and a one-hour trip.

Run from a clean checkout with Git history and the release tag. Follow
[development setup](../CONTRIBUTING.md#verification) on Linux or macOS.
On Linux, install GNU time at `/usr/bin/time`. Use an idle machine.
The command compiles each distinct revision with its locked dependencies
and pinned Rust toolchain in a new directory.
It reads the committed trees and accepts no private dataset or request file.

```sh
. ./scripts/env.sh
work=$(mktemp -d)
mkdir "$work/runs"
uv run --no-project --python 3.13 python -IB scripts/performance_history.py measure \
  --release v0.1.0 --output "$work/runs/0-1.json" --summary "$work/summary.md"
uv run --no-project --python 3.13 python -IB scripts/performance_history.py site \
  "$work/runs" "$work/site"
uv run --no-project --python 3.13 python -m http.server 8000 \
  --bind 127.0.0.1 --directory "$work/site"
```

Open [the local panel](http://127.0.0.1:8000/) and stop the server with
Ctrl+C. For an older run, check out its measured commit and use its
recorded tag. Run number zero denotes a local measurement.

## Interpret the measurements

For each service, the [runner](../scripts/performance/runner.py) starts
four pairs per reference, alternating AB and BA. Each build creates a
fresh graph for its three workloads. Protocol 2 measures a single
`viafold stream` client and a [loopback server](../scripts/performance/sample.py)
in separate processes. HTTP uses two clients, two workers and two routing
threads. Both interfaces verify 24 serial requests followed by 96 warm
requests across four passes, without retries. Protocol 1 timed HTTP only.

| Metric | Measurement boundary |
| --- | --- |
| Graph build and size | New CLI process through import, serialization and exit. Disk space is the saved graph length. Graph metrics are shared by the three workloads. |
| Start and load | Server launch through the listening message. The CLI has already read the file, so the file cache can be warm. |
| First request | One new loopback connection and the complete first response, before the serial reference pass. |
| CLI warm p50 and p95 | Nearest ranks from writing each request through reading its last frame, including both pipes. Hash comparison follows each measurement. |
| HTTP warm p50 and p95 | Nearest ranks within one server launch, including the loopback connection and client verification. |
| HTTP throughput | Verified warm requests divided by warm elapsed seconds. |
| CPU and peak RSS | Total user and system CPU time and peak resident memory per process, including startup, conditioning queries, warm work and shutdown. The server also handles one first request. The Python client is excluded. |

Both latencies include transport. Connection behavior can dominate a
short HTTP query. Neither value measures routing alone. Use the
[native comparison](measurements.md#compare-native-routers) to isolate
the search.

Compilation, package installation and image downloads are outside these
measurements. The panel shows each metric's minimum, median and maximum
across launches. The change is the median of candidate-to-baseline
ratios minus one, expressed as a percentage. A ratio of column medians
can give a different answer.

A [cost signal](../scripts/performance/result.py) requires all four
pairs to exceed the largest variation seen when running the current
binary against itself, including the reciprocal of each control ratio.
It covers warm p50, warm p95, CPU and peak RSS separately for the CLI
and server. A signal requires a complete, stable control and is
advisory. These are small synthetic workloads on shared machines.
Confirm a suspected regression on a controlled host with a representative
[paired workload](measurements.md#detect-performance-regressions).

## Measure peak memory

Linux can [retain a peak across exec](https://github.com/torvalds/linux/blob/v6.12/fs/exec.c#L951-L956).
In protocol 1 the launcher could set a higher peak than the command,
particularly with small graphs. The dashboard hides the two Linux RSS
rows and their signals for those runs. Original downloads still contain
the values. Do not use them to compare memory.

In protocol 2 a [small monitor](../scripts/measure_process.py) launches
each command on Linux. [GNU time](https://man7.org/linux/man-pages/man1/time.1.html)
reports the command's peak through exit in KiB. Launch times and CPU
totals include monitor overhead. On macOS we use the child's peak in
bytes directly. Both paths report MiB. The [regression test](../scripts/test_performance_memory.py)
keeps the launcher larger than the command and includes allocations
during shutdown. A missing Linux report fails the trial.

### Separate the executable from other resident pages

On Linux, `--summary` requests a second CLI replay **after** the paired
measurements finish. The [job summary and log](../.github/workflows/performance.yml)
include the median of four new launches for each build and workload.
The executable, inputs and number of passes are the same. Each launch
checks the answers against a separate run before it can contribute.
These figures do not change the dashboard, alerts or archived JSON.

The [probe](../scripts/performance/residency.py) reads the measured
child's [Linux memory maps](https://docs.kernel.org/filesystems/proc.html)
after the final reply and before closing its input. It reports sizes
in KiB and discards file names, process IDs and addresses.

| Column | Meaning |
| --- | --- |
| Peak | GNU time high-water mark over the separate process lifetime, including shutdown. |
| Resident | Sum of `Rss` across the child's mappings just after the last reply. |
| Executable | Resident pages mapped from the Viafold binary, identified by device and inode. Includes data sections. |
| Anonymous | Sum of `Anonymous` across all mappings. Includes more than the allocator's live objects. |
| Private dirty | Sum of `Private_Dirty` across all mappings. |

The last three categories can overlap. A snapshot can miss a temporary
allocation. These figures cannot reconstruct the peak or establish a
memory leak. A host without suitable procfs access shows `unavailable`.
Repeat on the target architecture and check the number of simultaneous
processes before sizing a deployment.

#### A second look at scheduled arrivals

The [x86-64 comparison](https://github.com/ToniFdezG/viafold/actions/runs/52998534887)
flagged a 2.90% increase in CLI peak RSS between 0.1.0 and `705adbe`.
We repeated the same scheduled arrivals on a separate Linux ARM64 host
(Apple M5, four CPUs, 2 GiB limit, 4 KiB pages, Rust 1.97.1).
We interleaved four release builds in 32 blocks. Each launch ran one
conditioning pass and four warm passes of 24 requests on the
171,920-byte graph. All replies matched. Twelve additional launches
per build sampled resident pages after the final response.

| Revision | Median peak (KiB) | Median resident (KiB) | Executable (KiB) | Private dirty (KiB) |
| --- | ---: | ---: | ---: | ---: |
| `c2ab2f8` (0.1.0) | 8,480 | 8,340 | 6,376 | 1,524 |
| `dda76ed` | 8,880 | 8,602 | 6,636 | 1,532 |
| `a26b677` | 9,008 | 8,790 | 6,824 | 1,526 |
| `705adbe` | 8,736 | 8,664 | 6,696 | 1,530 |

The last build used 256 KiB more at peak than 0.1.0 in the median
and had a higher peak in all 32 blocks. At the final response,
320 KiB of the 324 KiB difference in median resident sizes came
from mappings of the binary. This observation is specific to these
ARM64 builds. Inspect the measurements on the original architecture
before attributing a signal to the same cause.

#### Compare the CLI and the server separately

The [x86-64 job on `e4bccda`](https://github.com/ToniFdezG/viafold/actions/runs/53014801336/job/164153225649)
ran the extra CLI launches on Linux, AMD EPYC 7763, four CPUs.
For scheduled arrivals the dashboard flagged both the command and
the server against 0.1.0. Compare the CLI medians in the extra sample,
all in KiB. Each row has four launches.

| Build and scheduled request | Peak | Resident | Executable | Anonymous | Private dirty |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0.1.0, arrive | 10,234 | 10,200 | 7,628 | 1,554 | 1,554 |
| `e4bccda`, arrive | 10,606 | 10,542 | 7,942 | 1,554 | 1,554 |
| 0.1.0, depart | 10,298 | 10,292 | 7,658 | 1,580 | 1,580 |
| `e4bccda`, depart | 10,542 | 10,598 | 7,994 | 1,580 | 1,580 |

The larger resident samples coincide with more pages mapped from the
executable. The two anonymous medians are unchanged for each request.
Notice that the final resident sample can exceed the reported peak.
Linux uses different accounting for the [high-water mark](https://man7.org/linux/man-pages/man2/getrusage.2.html)
and the [per-mapping walk](https://docs.kernel.org/filesystems/proc.html).
Do not subtract the two columns to estimate temporary storage.

The [earlier HTTP signals](https://github.com/ToniFdezG/viafold/actions/runs/53011402837)
need a separate server measurement. On the ARM64 host above we ran
0.1.0 and `705adbe` with the same server and kernel sources as the
corresponding builds in that run. Use the [two-client workload](../scripts/performance/sample.py)
with 96 warm requests. Alternate order for 16 pairs of fresh processes.
Check every reply against the CLI and compare graph bytes. The table
gives the median paired difference, newer minus older. CPU covers
the child lifetime and p95 is per warm request over loopback.

| HTTP request | Graph bytes | Peak (KiB) | Higher peaks | CPU (ms) | Wall p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scheduled departure | 171,920 | +134 | 13/16 | −2.32 | −0.05 |
| Frequency arrival | 26,752 | +30 | 8/16 | +0.67 | +0.12 |

In eight further pairs per workload, the respective changes in
resident size were +134 and +64 KiB after the last reply. Mappings
from the executable grew by 128 and 64 KiB and anonymous memory by
4 and 0 KiB. All responses matched. Frequency arrivals had a higher
peak in only half of the timed pairs. These small workloads cannot
predict the cost of more clients, larger graphs or another CPU.

For example, the [later Linux run](https://github.com/ToniFdezG/viafold/actions/runs/53020575641/job/164172508657)
on an AMD EPYC 9V74 flagged a 2.66% increase for the scheduled
departure over HTTP against 0.1.0. Its extra **CLI** samples show
252 KiB more executable pages and 4 KiB more anonymous pages.
The CLI alone cannot explain a server peak.

## Follow a series

The host description, current compiler, protocol, input and request
hashes, seed and run settings identify a series. A change starts a
new series. The chart shows up to 16 compatible runs ending at the
selection. Select an earlier row to go back further. Download JSON for
the full run, including revision and executable hashes, the run link,
versions, coverage and spreads. Keep the graphical comparison within
the same series.

[Measurement CI](../.github/workflows/performance.yml) exercises relevant
pull requests without publishing. Pushes to `main`, stable releases and
manual runs on `main` append validated summaries on `performance-data`.
The run and attempt identify an immutable entry. Rerunning the same
attempt accepts only identical bytes. The [Pages build](../.github/workflows/performance-pages.yml)
reads that Git snapshot and the dashboard source on `main`. A maintainer
can rerun it on `main` after temporary artifacts expire. See the
[archive tests](../scripts/test_performance_workflow.py) and
[privacy boundary](../SECURITY.md#operating-boundary).
