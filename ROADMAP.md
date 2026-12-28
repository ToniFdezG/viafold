# Roadmap and verification

Our goal is one general-purpose graph for detailed journeys and
network analysis. A migration is ready when the intended workload
returns defensible answers within its resource budget. Assess each
workload separately. Never choose a search policy from a city, network
name, operator, host or benchmark.

## Current priorities

| Priority | State | Evidence and next decision |
| --- | --- | --- |
| Explain journey differences | Open on three networks | [Schedules](docs/reference-checks.md#journeys-with-opentripplanner) had 61 of 72 requests in common and [headways](docs/reference-checks.md#journeys-on-a-network-with-headways) had 64 of 72. [Mapped stations](docs/reference-checks.md#journeys-through-mapped-stations) had 86 of 96. A [source audit](docs/reference-checks.md#vehicle-evidence-across-three-networks) found no mismatches in 966 ride checks. The [optional margin after the minimum](docs/reference-checks.md#separate-the-passenger-margin-from-a-published-minimum) narrowed nine gaps. [Pathway times](docs/reference-checks.md#compare-station-walking-times) matched 6,454 directed steps at five speeds. Investigate the [seven remaining large gaps](docs/accuracy.md#compare-a-pathway-clock-with-a-complete-journey) on C, including entrance choice and final street links. |
| Preserve analysis accuracy | Verified for sampled matrices on two networks | The [one-minute panel](docs/reference-checks.md#sampled-matrices-with-r5r) and [seven additional sampling cases](docs/reference-checks.md#additional-window-and-percentile-checks) matched r5r, including zeros and unreachable percentiles. Compare accessibility totals, fare constraints and boundary cases on another independent network. |
| Lower memory and CPU | In progress | [Transfer rows](docs/measurements.md#compare-station-transfers-at-different-walking-speeds) and [trip storage](docs/measurements.md#compare-trip-label-storage) have matched comparisons. The [period index](docs/measurements.md#skip-inactive-headway-periods) reduced CPU on the headway panel. [Shared deadlines](docs/measurements.md#share-deadline-predictions) helped scheduled trips. [Shared walks](docs/measurements.md#reuse-walks-across-matrix-cells) cut repeat work on three networks. [Boarding and alighting limits](docs/measurements.md#discard-connections-that-miss-a-deadline) helped the scheduled panel only. [Inverse frequency clocks](docs/measurements.md#predict-deadlines-on-frequency-service) now cover exact and estimated periods. The [reverse search for through services](docs/measurements.md#follow-through-services-backwards) now uses dated trip identities. Individual deadlines can [reuse a verified path](docs/measurements.md#reuse-the-last-verified-journey). [Station bounds](docs/measurements.md#alternate-station-clocks) can be shared across passenger speeds. Measure tail latency and peak memory under several clients. |
| Discover service | Verified on three inventories | [Stop and line search](docs/catalogue.md) matched [independent inventories](docs/reference-checks.md#stop-and-line-inventories) after accounting for import exclusions. Verify cross-page reads during snapshot replacement and add station hierarchy lookup. |
| Deliver a reusable engine | In progress | [Rust, Python, CLI and HTTP](docs/installation.md) share the same graph. Check installed artifacts, failure recovery and packaging on each intended platform. The [source repository](https://github.com/ToniFdezG/viafold) is public. Review [licensing](LICENSE) before a package release. |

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
| Service planning | [Fleet and supply](docs/service.md), [loads and occupancy](docs/assignment.md) | Test capacity-constrained boarding and rerouting separately. A measured overload does not predict who waits for the next vehicle. |
| Time and predictions | [Service clocks](tests/clock.rs), [dated delays and alerts](docs/realtime.md) | One graph has one agency time zone. Cross-zone service, added trips and vehicle location queries remain open. |
| Street and transit modes | [Station access](docs/stations.md), [street profiles](tests/streets.rs) and [scenarios](docs/advanced.md#test-a-service-change) | Shared vehicles, parking transfers and time-dependent traffic need independent data, route feasibility and validation. |
| Interoperability | [Migration guide](docs/migration.md), [exports](docs/export.md) and [advanced Rust APIs](docs/advanced.md) | Existing client protocols need adapters. Several scenario and fare operations are available only in Rust. |

## Keeping this page current

Update the affected row when a change moves a priority or changes a
limit. Link the test or measured comparison and name the next decision.
Record the revision, input class and tradeoffs in the [engineering log](CHANGELOG.md)
and keep non-public evidence outside Git. A passing build alone does
not establish routing equivalence.
