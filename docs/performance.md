# Read a Viafold performance comparison

[Workflow runs](https://github.com/ToniFdezG/viafold/actions/workflows/performance.yml) · [Local measurements](measurements.md#detect-performance-regressions) · [Accuracy](accuracy.md)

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
The first HTTP request, every serial response and all warm responses
must match it byte for byte. The check includes the matrix end record.
A missing frame, failed server or inconsistent replay invalidates the
measurement. A failure never becomes an unreachable trip.

An answer change, graph difference or incomplete comparison suppresses
the relative change and raises a separate check in Actions. The
[archive](../scripts/performance/archive.py) retains the evidence.
Investigate any loss of reachable trips before interpreting the timings.
Agreement across versions does not establish accuracy against a timetable
or another engine. See the [independent checks](reference-checks.md).

## Reproduce the workloads

Protocol 1 uses the [synthetic street grid](../scripts/make_grid.py)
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
Use an idle machine. The command compiles each distinct revision with
its locked dependencies and pinned Rust toolchain in a new directory.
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
fresh graph for its three workloads. Each workload launches a separate
[loopback server](../scripts/performance/sample.py). The warm phase uses
two clients, two workers, two routing threads and four passes. Each
launch verifies 96 warm requests with no retries.

| Metric | Measurement boundary |
| --- | --- |
| Graph build and size | New CLI process through import, serialization and exit. Disk space is the saved graph length. Graph metrics are shared by the three workloads. |
| Start and load | Server launch through the listening message. The CLI has already read the file, so the file cache can be warm. |
| First request | One new loopback connection and the complete first response, before the serial reference pass. |
| Warm p50 and p95 | Nearest ranks within one server launch, including transport and client verification. |
| Throughput | Verified warm requests divided by warm elapsed seconds. |
| CPU and peak RSS | User plus system CPU time and maximum resident memory for each child. Server totals include startup, first, serial, warm and shutdown work. The Python client is excluded. |

Compilation, package installation and image downloads are outside these
measurements. The panel shows each metric's minimum, median and maximum
across launches. The change is the median of candidate-to-baseline
ratios minus one, expressed as a percentage. A ratio of column medians
can give a different answer.

A [cost signal](../scripts/performance/result.py) requires all four
pairs to exceed the largest variation seen when running the current
binary against itself, including the reciprocal of each control ratio.
It covers warm p50, warm p95, server CPU and server peak RSS. No cost
signal is issued without a complete, stable control. A signal is
advisory. These are small synthetic workloads on shared machines.
Confirm a suspected regression on a controlled host with a representative
[paired workload](measurements.md#detect-performance-regressions).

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
