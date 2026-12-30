# Working on Viafold

## Required reading

Read [README.md](README.md) first, then [the architecture](ARCHITECTURE.md)
and [the development guide](CONTRIBUTING.md). Use the [documentation index](docs/README.md)
to locate the user workflow. Check the current
[release notes](RELEASES.md) for graph migrations and protocol changes.
Update a guide in the same commit when its guarantees change.

Viafold is a general-purpose routing library. A client can supply its own
travel policy. Keep city names, provider IDs, destinations, local calendars,
tuning constants and product workflows out of search code. A benchmark
from one network cannot justify a global default. Keep each network
usable by analysis and detailed journey queries without a second engine.
Choose search strategies from the actual request and graph structure.
Never dispatch on a known dataset, operator, host or benchmark. Keep
location-specific settings in the caller. Check optimizations against
independent reference calls and structurally different networks.

## Before changing an area

| Area | Read | Verify |
| --- | --- | --- |
| OSM, GTFS and saved graphs | [Kernel](crates/kernel/src), [source record](THIRD_PARTY.md) | Direction, disconnected streets, feed namespaces, service exceptions, byte limits, corrupt files and round trips. Version incompatible formats and document the rebuild. |
| Station paths and boarding | [Profiles](docs/stations.md), [stop access](tests/stop_access.rs), [fixtures](tests/stations.rs), [street tests](tests/streets.rs) | Check signed stairs, entrance direction, inaccessible vehicles, missing declarations, time versus distance, overlays, graph reload and station steps in the actual itinerary. |
| Service clock | [Clock inputs](docs/protocol.md#convert-a-service-clock) and [time zone comparison](scripts/compare_clocks.py) | Verify gaps, repeated times, non-hour offsets, overnight service and shared day origins for calendars and predictions. |
| Transit catalogue | [Filters](docs/catalogue.md) and [tests](tests/catalogue.rs) | Compare every page with an independent inventory. Check tied distances, antimeridian bounds, station coordinates, scoped IDs, service exceptions, rejection counts and snapshot changes. |
| Stop boards | [Protocol](docs/protocol.md#check-departures-and-arrivals) and [board tests](tests/stop_board.rs) | Check loops, permissions, service-day origins, half-open intervals, headway-only entries, cancellations, predictions, dense periods and stable output limits. |
| Through services | [Linked trips](docs/protocol.md#staying-on-board) and [fixtures](tests/linked.rs) | Compare boardings, on-board dwell, fares, route IDs, real-time misses, closed platforms, branches and service dates in both detailed and analytical searches. |
| Realtime snapshots | [Operator guide](docs/realtime.md), [codec](src/realtime/codec.rs) | Recreate protobufs with official bindings. Check feed, date and sequence identity, overtaking, expiry, an unsuccessful refresh, a pinned reader and an unchanged base graph. |
| Street and transit search | [Architecture](ARCHITECTURE.md), [fixture oracle](tests/support/timetable.rs) | Both directions, direct and transfer walks, inclusive boundaries and reconstructed durations. Test the previous, exact and next second. |
| Time matrices and accessibility | [Protocol](docs/protocol.md), [differential tests](tests/reference.rs) | Every cell including nulls, units, percentile order, seeded headways, repeated samples, thread and chunk invariance and cancellation. |
| Journey matrices | [Journey matrix](src/journey_matrix.rs), [clock searches](crates/kernel/src/itinerary/options/clocks.rs) | Match every cell against a single route, including latest departures, transfer rules, status, walking, boardings and estimates. Test chunking, cancellation and exports. |
| Passenger assignment | [Guide](docs/assignment.md) and [tests](tests/assignment.rs) | Conserve weights across pairs, runs, segments and transfers. Check repeated stops, calendars, estimates, feed scoping, cancellation and chunk independence. Compare [capacity](tests/assignment/capacity.rs) with individual departures and leave pooled headways unassessed. |
| Service and fleet planning | [Guide](docs/service.md) and [tests](tests/supply.rs) | Compare bands against expanded departures, occupancy against a time sweep and distinct vehicles across feeds, block changes, linked trips, overlaps and turnaround policies. |
| Facilities and catchments | [Facility guide](docs/facilities.md), [tests](crates/kernel/src/location/tests.rs) | Compare exact results with all subsets. Check fixed sites, capacities, ties, isolated demand, integer and fractional costs, cutoff inclusion, proof limits and supply conservation. |
| Isochrones | [Reach](src/reach.rs), [grid](crates/kernel/src/isochrone/grid.rs) | Compare surface cells before polygons. Check coordinate order, closure, winding, holes, empty output, boundaries and allocation limits. |
| Rust API and stream | [API](src/lib.rs), [protocol](docs/protocol.md), [stream test](tests/stream.rs) | Public types, invalid and unknown input, terminal records, strict estimate rules, partial output, sink failure and redaction. Include a working example. |
| File exports | [Schema](docs/export.md), [tests](tests/tables.rs) | Compare all fields with an independent reader, including nulls, zeros, failed writes, group boundaries and repeated departures. Keep HTTP read-only. |
| Storage and performance | [Measurement procedure](docs/measurements.md) | Separate compilation, loading, first request and warm queries. Report CPU, wall time, peak RSS and disk together with answer comparisons. |
| Shared HTTP graphs | [Operator guide](docs/graphs.md), [graph tests](src/bin/viafold/http/graphs/tests), [loopback](scripts/check_graphs.py) | Check independent clocks, cancellation, selectors, temporary and overlapping reservations, idle eviction, rejected loads and failed refresh. Compare each reply with the isolated server and CLI. |
| Python and HTTP | [Python](docs/python.md), [HTTP](docs/http.md), [installation](docs/installation.md) | Run `./scripts/check_python`, exercise the installed wheel and verify the actual loopback service. Check cancellations and limits with no data or paths in logs. |
| Containers | [Docker guide](docs/docker.md), [security](SECURITY.md), [container CI](.github/workflows/containers.yml) | Run `scripts/check_container.py` and `scripts/check_compose.py` on a trusted build. Compare all records, verify access controls, restart, limits, graph replacement and shutdown. Keep keys outside Git and images. |
| Distribution | [Security](SECURITY.md), [provenance](THIRD_PARTY.md), [CI](.github/workflows/ci.yml) | Input provenance, notices, changed dependencies, clean checkout, reproducible fixtures and least-privilege CI. |

## Change policy

- Reproduce a defect with a small deterministic regression test first.
  Fix its cause. Explain the limitation if the evidence is inconclusive.
  Keep a failing case even when a larger comparison agrees on aggregate.
- Document public types, units, ordering, tie rules and error conditions.
  Preserve the distinction between an unreachable result, unsupported
  input and search failure. Never convert an estimate to a published time.
- Study upstream mechanisms in separate checkouts at recorded revisions.
  Trace a decision through both code paths and reduce disagreements to a
  fixture before adopting a rule. Run [native comparisons](docs/measurements.md#compare-native-routers)
  when measuring the kernel and [route comparisons](docs/measurements.md#compare-native-journeys)
  for journey changes. Use comparable client interfaces for a
  separate end-to-end measurement. Report any difference in semantics.
- Keep CLI, HTTP and language bindings outside the search kernel. Keep
  scenario changes isolated from the base graph. Reuse typed library
  entry points instead of duplicating algorithms in adapters.
- Try changes on synthetic and independently sourced networks. Check
  street-only, multiple feeds and frequency service where relevant.
  Distinguish published, projected, inferred and synthetic results.
  Compare matched requests and report mismatches in coverage separately.
- Bound caches, allocations and parallel work. Document eviction and
  invalidation keys. Verify results after eviction, reload and concurrent
  use. A resource limit may fail explicitly. It must not silently truncate
  feasible journeys or turn a missing result into zero.
- Retain only upstream code used by a documented capability. Preserve
  notices, mark adapted files and update [THIRD_PARTY.md](THIRD_PARTY.md)
  with the revision, source paths, local changes and verification.
  Do not import entire upstream trees.
- Follow [SECURITY.md](SECURITY.md). Use disposable directories for tests.
  Keep real feeds, generated networks, keys, private workload traces and
  precise passenger locations outside Git and logs.

## Environment and checks

Use the pinned Rust toolchain, locked dependencies and a POSIX shell.
For local Python helpers use Python 3.13 through uv. Never install packages
directly with pip. From the repository root, run

```sh
. ./scripts/env.sh
./scripts/check
./scripts/demo
```

The check includes formatting, Clippy, workspace tests, documentation and
source policy. See [coverage](CONTRIBUTING.md#native-coverage) for the
separate per-component checks. For fixture changes reproduce the files from their generators.
For performance changes run release builds on identical inputs. Record
host, tool versions, graph revision, workload, seeds, repetition count and
the meaning of each metric. Keep previous measurements clearly dated.
For documentation, execute examples, check links and verify diagrams
against the code and text. Prefer accessible technical diagrams with a text
equivalent. Check the [reproducible diagrams](docs/computations.md#reproduce-the-diagrams)
when changing the examples or calculations. Preserve the approved logo.

## Language, commits and delivery

- Reply in the user's language. Write code, identifiers, developer messages,
  comments, documentation, release notes and commits in English.
- Use `type/short-description` branches in English kebab case. Commit each
  independently verified change locally with its tests and documentation.
  Use Conventional Commits and an imperative subject. Inspect
  `git diff --cached --check` and `git diff --cached` before committing.
  Preserve history and unrelated work.
- Update the [roadmap](ROADMAP.md) when a priority, a capability or
  its verification status changes. Link the evidence and identify the
  remaining decision. Keep results tied to the measured revision.
- Add an English entry to today's local `## YYYY-MM-DD` heading in
  [CHANGELOG.md](CHANGELOG.md), newest first. Include checks and limitations.
  Add user-visible changes under Unreleased in [RELEASES.md](RELEASES.md).
  Store local evidence under `research-evidence/YYYY-MM-DD-description/`
  outside Git. Keep reproducible synthetic inputs and tests in Git.
- Push only on request. Check the target repository and branch first.
  Push the local topic branch, verify its remote revision and open a
  pull request. Check the proposed merge in CI. The repository, commits,
  pull requests and CI logs are public. Keep restricted inputs and local
  evidence out of all four. Visibility changes and package uploads need
  separate approval.
- When a merge is requested, check that the reviewed head is unchanged
  and preserve the original commits. Fast-forward the local main branch
  and verify the integrated revision in CI. After a successful merge,
  remove the merged topic branch locally and on the remote. First check
  that the branch tip is the merged commit's ancestor and has not moved.
  Leave unrelated branches and local work untouched.
- Before handoff, report verified behavior, regressions, assumptions,
  measurements, untested cases and any pending checks. Keep policy
  experiments opt-in until their scope and tradeoffs are documented.
