# Roadmap and verification

Our goal is one general-purpose graph for detailed journeys and
network analysis. A migration is ready when the intended workload
returns defensible answers within its resource budget. Assess each
workload separately. Never choose a search policy from a city, network
name, operator, host or benchmark.

## Project checkpoint

**28 December 2026 · Development preview.** The last routing change
is [68a3e19](https://github.com/ToniFdezG/viafold/commit/68a3e1958ee16066fa30ae2929f83380699533ed).
The [source](https://github.com/ToniFdezG/viafold) is public. Original
work uses [MIT](LICENSE). Keep the [third-party notices](THIRD_PARTY.md).
Build from source until a registry release is available. New graphs
use format 8. Format 7 stays readable and retains
its version on save. [Rebuild](RELEASES.md) to include the new station
attributes.

### What works today

- [One graph](ARCHITECTURE.md) serves journeys, departure and arrival
  matrices, sampled travel times, accessibility and isochrones through
  [Rust, Python, CLI and local HTTP](docs/installation.md). Check the
  [operation guide](docs/README.md) for catalogues, predictions,
  assignment, fleet planning, facilities and file exports.
- The [sampled r5r comparison](docs/reference-checks.md#sampled-matrices-with-r5r)
  matched 291,200 distinct cells on two networks. The [additional cases](docs/reference-checks.md#additional-window-and-percentile-checks)
  matched 1,123,200 cells, including missing values. These are historical
  panels on projected schedules. Repeat them on the proposed adoption
  revision.
- [Transfer margins and station clocks](docs/reference-checks.md#compare-station-walking-times)
  are explicit policy choices. The optional `otp` clock matched all
  6,454 directed step observations at five speeds. That check excludes
  lifts and path selection. With `after_minimum` and `otp`, 86 of 96
  requests on the station network (C) succeeded in both engines. The median absolute gap on
  shared journeys was 7 seconds. Seven gaps exceeded five minutes.
- Optimizations cover [frequency deadlines](docs/measurements.md#predict-deadlines-on-frequency-service),
  [through services](docs/measurements.md#follow-through-services-backwards),
  [path replay](docs/measurements.md#reuse-the-last-verified-journey) and
  [walking speeds](docs/measurements.md#alternate-station-clocks).
  The last change reduced CPU on alternating profiles. Peak memory
  rose slightly and new locations at a fixed speed could be slower.
  The [engineering log](CHANGELOG.md#2026-12-28) separates the test
  panels and records the baseline for each.

### Where to resume

1. **Reproduce the baseline.** Read [AGENTS.md](AGENTS.md) and follow
   [verification](CONTRIBUTING.md#verification). Run `./scripts/check`
   and `./scripts/demo` on a clean checkout. Use the same input revisions
   and policies on both sides of any [new comparison](docs/measurements.md#before-replacing-a-reference-engine).
   Synthetic fixtures are in Git. Operational feeds and point sets are
   external.
2. **Trace the seven outliers first.** Reproduce the [four groups of cases](docs/accuracy.md#compare-a-pathway-clock-with-a-complete-journey)
   in small fixtures. Fix the vehicle and direction, compare the entry,
   connector, station path and exit separately, then replay the last
   feasible departure and the next second. Preserve access restrictions,
   physical distance and the distinction between an estimate and a
   timetable. Recheck all three panels, including trips found by only
   one engine.
3. **Repeat the resource and accuracy checks.** Separate cold, newly
   visited and repeated locations at fixed and changing speeds with
   one and four clients. Compare p95, CPU and peak RSS with identical
   replies. Add a third independent matrix input, then compare weighted
   access and fares before proposing a migration.
4. **Before publishing packages**, verify the dependency inventory and
   redistribution notices for each binary, clean installation, upgrades
   and rollback on each target platform. Keep preview upload guards
   enabled until a release is approved. Report sensitive issues via
   [private disclosure](SECURITY.md).

## Current priorities

| Priority | Verified so far | Next decision |
| --- | --- | --- |
| Explain journey differences | Journeys found in both engines and median absolute gaps were [61/72 and 32 s on A](docs/reference-checks.md#journeys-with-opentripplanner), [64/72 and 69 s on B with full waits](docs/reference-checks.md#journeys-on-a-network-with-headways), and [86/96 and 7 s on C with the comparison clock](docs/reference-checks.md#compare-station-walking-times). | Trace the [remaining differences](docs/accuracy.md#compare-a-pathway-clock-with-a-complete-journey). The [ride audit](docs/reference-checks.md#vehicle-evidence-across-three-networks) found no mismatches in 966 ride checks. It does not validate street access. |
| Preserve analysis accuracy | Sampled matrices matched on one scheduled and one multi-feed frequency network. | Compare accessibility totals, fares and cutoff boundaries on a third input. |
| Lower memory and CPU | [Shared deadlines](docs/measurements.md#share-deadline-predictions), [shared walks](docs/measurements.md#reuse-walks-across-matrix-cells) and [station bounds](docs/measurements.md#alternate-station-clocks) reduced repeat work in different workloads. | Measure concurrent requests and the cost of filling caches. Use the same graph for all clients. |
| Discover service | [Stop and line search](docs/catalogue.md) matched three [independent inventories](docs/reference-checks.md#stop-and-line-inventories) after import exclusions. | Verify cross-page reads during snapshot replacement and add station hierarchy lookup. |
| Distribute the engine | The [source installation](docs/installation.md) supports local builds. CI tests Linux wheels. | Check recovery, upgrades and [binary notices](THIRD_PARTY.md#changes-and-distribution) on each target platform. |

For earlier performance work see [transfer rows](docs/measurements.md#compare-station-transfers-at-different-walking-speeds),
[trip storage](docs/measurements.md#compare-trip-label-storage),
[inactive periods](docs/measurements.md#skip-inactive-headway-periods)
and [boarding limits](docs/measurements.md#discard-connections-that-miss-a-deadline).
The benefits varied by workload.

## Conditions for adoption

Check each item on the **same revision** and the **same inputs**.
A historical measurement identifies a baseline. Repeat it after a
material change. See the [full procedure](docs/measurements.md#before-replacing-a-reference-engine).

- **Accuracy.** Compare all cells, missing values and coverage in both
  directions. Inspect [service evidence](docs/accuracy.md#check-a-vehicle-before-changing-the-walk),
  individual transfers and deadlines at one-second boundaries. Explain
  outliers before accepting different choices. Keep estimates explicit.
- **Resources.** Measure construction, graph bytes, cold load, warm p50
  and p95, total CPU and peak RSS. The proposed engineering target is
  at least 50% lower CPU and peak memory on equivalent work without a
  worse p95. Check at least three contrasting inputs, a multi-feed
  network and one and four clients. Report regressions separately.
- **Robustness.** Exercise [reload and malformed inputs](tests/import.rs),
  [service changes](tests/native.rs), [concurrent snapshots](tests/realtime.rs)
  and [cancellation](tests/cancellation.rs). Check a street-only graph,
  disconnected stops, loops, overnight service and headway estimates.
- **Operations.** Test the [installed package](scripts/check_install.py),
  [loopback server](scripts/check_http.py), [coverage](CONTRIBUTING.md#native-coverage)
  and rollback on a clean installation. Replay the consuming workload
  outside this repository before switching it over.

## Capabilities to extend

| Area | Available evidence | Remaining work |
| --- | --- | --- |
| Travel analysis | [Journey matrices](tests/journey_matrix.rs), [isochrones](docs/protocol.md#reach), [accessibility](docs/protocol.md#accessibility) and [catchments](docs/facilities.md) | Compare surface cells and weighted totals to independent results on additional networks. |
| Service planning | [Fleet and supply](docs/service.md), [loads and occupancy](docs/assignment.md) | Model denied boardings, waiting and rerouting when a vehicle fills. Check passenger conservation and departure order. Current capacity checks report overloads. |
| Time and predictions | [Service clocks](tests/clock.rs), [dated delays and alerts](docs/realtime.md) | One graph has one agency time zone. Cross-zone service, added trips and vehicle location queries remain open. |
| Street and transit modes | [Station access](docs/stations.md), [street profiles](tests/streets.rs) and [scenarios](docs/advanced.md#test-a-service-change) | Flexible service zones, shared vehicles, parking transfers and time-dependent traffic need independent data, route feasibility and validation. |
| Interoperability | [Migration guide](docs/migration.md), [exports](docs/export.md) and [advanced Rust APIs](docs/advanced.md) | Expose the remaining fare, scenario and individual sample operations to Python and the protocol with Rust equivalence tests. R and JavaScript clients currently need an adapter. |
| Frequency service | [Wait policies](docs/protocol.md#frequency-waits) and [sampling](docs/protocol.md#matrix) | Evaluate groups of attractive lines where a rider takes the first suitable vehicle. Check combined waits and frequency-weighted demand splits against independent examples. |
| Graph reuse | [Saved graphs](docs/installation.md#your-first-network) | Automate build reuse only with verified input content, ordered feed names, options and format version. Test replacements of identical byte length and interrupted writes. |

## Keeping this page current

Update the affected row when a change moves a priority or changes a
limit. Link the test or measured comparison and name the next decision.
Record the revision, input class and tradeoffs in the [engineering log](CHANGELOG.md)
and keep non-public evidence outside Git. A passing build alone does
not establish routing equivalence.
