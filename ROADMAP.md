# Roadmap and verification

Our goal is one general-purpose graph for detailed journeys and
network analysis. A migration is ready when the intended workload
returns defensible answers within its resource budget. Assess each
workload separately. Never choose a search policy from a city, network
name, operator, host or benchmark.

| When | Priorities |
| --- | --- |
| Now | Check [matrix accuracy and cost](#resume-routing-comparisons), review [memory signals](#track-performance-over-time) and [profile managed imports](#extend-network-analysis-and-language-support). |
| Next | Repeat [first use](#make-the-first-trip-easy-to-reproduce) with independent readers and [compare public workloads](#extend-integrations-and-independent-comparisons). |
| Before wider adoption | Review [integration requirements](#conditions-for-adoption) and the [support policy](SECURITY.md#supported-releases-and-response) before expanding the [client interfaces](#extend-network-analysis-and-language-support). |

[Evidence and next checks](#evidence-and-next-checks) · [Engineering history](CHANGELOG.md)

## Project checkpoint

**31 December 2026 · [Performance history](https://tonifdezg.github.io/viafold/) online.**
The [first comparison](https://github.com/ToniFdezG/viafold/actions/runs/52968230985)
matched all responses in 18 groups. [Read the limitations](docs/performance.md#measure-peak-memory)
before interpreting memory or latency. The [first-use checks](#make-the-first-trip-easy-to-reproduce)
exercise the published files separately.

**31 December 2026 · Docker 0.1.0-r1 published.** [Run the offline demo](docs/docker.md)
or [copy the Compose example](docs/docker.md#copy-the-examples-from-the-image)
without a source checkout. Both Linux platforms passed the
[anonymous pull checks](https://github.com/ToniFdezG/viafold/actions/runs/52959588619).

**30 December 2026 · 0.1.0 published.** Install [Python from PyPI](https://pypi.org/project/viafold/0.1.0/)
or [download the CLI](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0).
[Public installation checks](https://github.com/ToniFdezG/viafold/actions/runs/52828624271) passed on
Linux x86_64, macOS arm64 and Windows x86_64. The two distributions
contain the same native command on each platform. The
[first matrix](docs/python.md#try-a-matrix-offline) uses bundled inputs.
See the [skill trial](docs/agents.md#after-publication-of-010) for
what an assistant found and ran. A first human reading is still open.

The [public repository](https://github.com/ToniFdezG/viafold) includes
[local HTTP service](docs/http.md) for one or more
[independent graphs](docs/graphs.md). Set limits for connections,
active and waiting requests, routing threads and graph memory.
These limits cover different resources. Measure [timely replies](docs/measurements/http-rate.md)
and [recovery after disconnects](docs/measurements/disconnect.md)
on the intended host. [Wide walks and mixed workloads](docs/measurements/point-access.md)
have different memory and latency costs.
See the [engineering log](CHANGELOG.md#2026-12-31) for the latest
checks and remaining limitations.

Original work uses [MIT](LICENSE). Keep the [third-party notices](THIRD_PARTY.md).
Use a verified package or build from source. New graphs
use format 8. Format 7 stays readable and retains its version on save.
[Rebuild](RELEASES.md) to include the new station attributes.

### What works today

- [One graph](ARCHITECTURE.md) serves journeys, departure and arrival
  matrices with [compact or full results](docs/protocol.md#duration-only),
  sampled travel times, accessibility and isochrones through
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
  With the additional [exact entrance option](docs/reference-checks.md#compare-exact-entrances)
  the median fell to zero and six gaps exceeded five minutes. Every
  input point on C is a published entrance. Keep the street approach
  for ordinary addresses.
- [Direct street searches](ARCHITECTURE.md#direct-walks-and-bicycle-rides)
  consider fast station passages and transfer distances.
  [Street tests](docs/measurements.md#check-direct-street-searches)
  found a lower warm p95 on foot and by bike in all nine groups.
  The first request can take longer. The
  [station access change](docs/stations.md#start-at-a-known-entrance)
  is opt-in. The [engineering log](CHANGELOG.md#2026-12-29) records
  the baseline and checks.
- Optimizations cover [frequency deadlines](docs/measurements.md#predict-deadlines-on-frequency-service),
  [through services](docs/measurements.md#follow-through-services-backwards),
  [path replay](docs/measurements.md#reuse-the-last-verified-journey) and
  [walking speeds](docs/measurements.md#alternate-station-clocks).
  [Skipping impossible transfers](docs/measurements.md#skip-impossible-transfers)
  reduced CPU at both fixed and alternating speeds. The first
  four-client comparison used about 7 MiB more at peak. A subsequent
  [street storage change](docs/measurements.md#compact-street-geometry)
  reduced that workload's peak by 38 MiB at a cost in startup time.
  The [engineering log](CHANGELOG.md#2026-12-29) separates the test
  panels and records the baseline for each.
- [Timed walks](docs/measurements.md#time-limited-pedestrian-access)
  used 6–28% less CPU for new locations. For repeated locations,
  [walking extents](docs/measurements.md#replay-a-walking-extent)
  halved the space occupied by the 24 endpoint walks on two networks
  and cut it by 49% on the third. [Transfer reuse](docs/measurements.md#reuse-directed-transfers)
  eliminated 60–78% of the street searches for changes. End-to-end
  CPU and p95 on the six-feed panel rose slightly in that comparison.
  A subsequent [boarding limit](docs/measurements.md#limit-the-last-useful-boarding)
  reduced CPU by 18–20% on that network. Gains were concentrated in
  forward searches.
- With [a bounded station history](docs/measurements.md#retain-recent-station-clocks),
  alternating speeds on C cut four-client p95 from 347 to 10 ms but
  increased peak RSS by 7.7 MiB. [Sharing distances and counting
  boardings by stop](docs/measurements.md#http-and-the-combined-change)
  reduced the mixed-speed peak by 0.5–3.8 MiB with four clients.
  Fixed-speed p95 still increased in some groups.

### Where to resume

1. **Reproduce the baseline.** Read [AGENTS.md](AGENTS.md) and follow
   [verification](CONTRIBUTING.md#verification). Run `./scripts/check`
   and `./scripts/demo` on a clean checkout. Use the same input revisions
   and policies on both sides of any [new comparison](docs/measurements.md#before-replacing-a-reference-engine).
   Synthetic fixtures are in Git. Operational feeds and point sets are
   external.
2. **Check matrix accuracy.** Repeat the [scheduled checks](docs/measurements/matrix-schedules.md).
   Test [published frequency periods](#resume-routing-comparisons) separately and
   together with scheduled passing. Retain the current fast path if it slows down.
3. **Check release and support guidance.** Review any [advisory
   findings](SECURITY.md#check-public-advisories) and repeat the
   [maintenance drill](docs/releasing.md#repeat-the-maintenance-drill)
   for a new release. Update the [citation](docs/releasing.md#update-the-software-citation)
   after verifying the published files. Continue the [clean-session checks](docs/agents.md#measure-discovery-separately)
   with independent readers. Recheck the [directed approach](docs/reference-checks.md#trace-the-one-way-approach)
   before changing how stops connect to streets.
4. **Review the [performance history](#track-performance-over-time).**
   Check reachability before costs. Follow the [method](docs/performance.md)
   to confirm signals away from shared runners. Inspect the separate
   [Linux samples](docs/performance.md#separate-the-executable-from-other-resident-pages)
   before attributing a peak to the search. Check [reader costs](docs/measurements.md#read-list-offsets-in-place)
   separately from a managed refresh. Verify the next stable
   release marker on the live timeline.

## Current priorities

### 1. Verify the first Python and CLI release

- [x] Build [Python wheels and standalone commands](docs/installation.md#platform-scope)
  from [one integrated revision](https://github.com/ToniFdezG/viafold/actions/runs/52825307756)
  (`c2ab2f8`). Record the tested OS, CPU and interpreter. Document API
  stability, readable graph formats and rebuild requirements in the
  [release notes](RELEASES.md).
- [x] [Try the first matrix from the CLI archive](docs/installation.md#try-the-bundled-cli-example).
  Check both journeys, missing values and the matrix end record using
  the packaged example in a fresh directory.
- [x] [Reproduce the native notices](THIRD_PARTY.md#binary-distribution-terms)
  for three build targets. Check all package identities and dependency
  edges against Cargo. Refuse an incomplete CLI inventory during
  [installation and rollback](scripts/test_cli.py).
- [x] Include an offline [GPWv4.11 mask](THIRD_PARTY.md#population-screening-for-gtfs-stops)
  for [stop validation](tests/validate.rs). Reproduce all cells, report
  missing estimates separately and keep the mask out of graph builds.
- [x] [Prepare a candidate locally](docs/installation.md#prepare-a-local-candidate).
  Record the source revision, interpreter, platform and SHA-256 digests.
  Reject plain Linux platform tags and test each installed archive.
- [x] [Test distribution metadata](docs/installation.md#test-distribution-metadata)
  separately from guarded previews. Resolve the pinned version locally
  and check the rendered installation example before any upload.
- [x] [Compare distributed files to the checkout](scripts/test_package.py).
  Check the Python modules, typing marker, notices and example inputs
  before candidate installation. [Reject changed notices and ZIPs](scripts/test_cli.py)
  even when a fresh checksum describes the changed bytes.
- [x] Compare every [command ZIP member with its wheel](scripts/package_cli.py)
  before recording a candidate. [Test a changed executable](scripts/test_cli.py)
  with a matching ZIP checksum and inspect all three platform layouts
  without running foreign commands.
- [x] [Verify the packaged dependency graph](scripts/test_notices.py)
  without Cargo. Check every component name, version and directed edge
  against the [reviewed graph digest](THIRD_PARTY.md#binary-distribution-terms)
  before a candidate installation.
- [x] Verify the [dependency inventory and redistribution notices](THIRD_PARTY.md#changes-and-distribution)
  during packaging. Check hashes, [offline installation and rollback](scripts/check_wheel.py),
  and the [command archive](scripts/check_cli.py)
  on all three hosts, including the final builds. Routine CI discards
  the files. Report sensitive issues via [private disclosure](SECURITY.md).
- [x] Check the [rendered Python project page](docs/installation.md#check-the-python-project-page)
  locally with versioned diagrams, public links and a narrow viewport.
  Test light and dark colors, with and without images.
- [x] Test the [rendered page](python/PYPI.md) in fresh Codex projects
  with a supplied wheel. Compare the example and the saved graph.
  [Check offline installation](scripts/test_project_page.py) in a new
  folder and on a second run. [Initialize the project with uv](scripts/check_wheel.py)
  before the first installation. Explain how the ZIP name affects a
  [route filter](docs/installation.md#your-first-network).
- [ ] Ask a first-time human reader to reproduce the example, explain
  the missed connection and [switch to local files](docs/installation.md#your-first-network).
  Record where the reader gets stuck.
- [x] Configure a pending [Trusted Publisher](docs/releasing.md#check-the-release-scope)
  and restrict the environment to the release tag. The pending entry
  does not reserve the project name.
- [x] Separate [artifact retention and publishing](docs/releasing.md)
  from routine tests. Check a complete set against one run and reject
  a different [provenance digest](scripts/test_collect_release.py).
- [x] [Compare package inputs](scripts/test_package.py) across Git
  checkout modes. Reject the [first retained set](https://github.com/ToniFdezG/viafold/actions/runs/52815034605)
  at `b6d38bf`. The Windows typing marker differed by one byte.
  Keep the exact source check and rebuild all three platforms.
- [x] [Verify the retained files](https://github.com/ToniFdezG/viafold/actions/runs/52825307756)
  against all three jobs. Download all eight CLI assets, [rehearse the handoff](https://github.com/ToniFdezG/viafold/actions/runs/52827681318)
  and [publish the original wheels](https://github.com/ToniFdezG/viafold/actions/runs/52828380079).
  Check project creation, each file and all three PyPI attestations.
- [x] Add a [read-only check of the public downloads](docs/releasing.md#test-the-public-downloads).
  Check all archive hashes and the Python resolution before installation.
- [x] [Check the version in the installation guides](scripts/test_skill.py)
  against the distribution command. Keep registry availability and
  the instructions for a supplied local file separate.
- [x] [Verify public downloads](https://github.com/ToniFdezG/viafold/actions/runs/52828624271)
  on three hosts. Keep [platform results](docs/installation.md#platform-scope)
  separate from the local rehearsal.

### 2. Help people and agents find and use Viafold

- [x] Link the [offline Python example](examples/first_matrix.py) from
  the [README](README.md#try-it) and describe the task in the
  [package metadata](pyproject.toml). Link status, prerequisites,
  data formats and guides from the README badges.
- [x] Align the GitHub description and topics with the question
  “How do I compute multimodal travel-time matrices in Python with
  OpenStreetMap and GTFS?” Keep the [documentation index](docs/README.md).
  In one local comparison, adding `llms.txt` gave no extra correct
  answers. [Two public repository searches](docs/agents.md#measure-discovery-separately)
  found the source. Check discovery in new assistant sessions and
  after registry publication separately.
- [x] Package a [Viafold skill](docs/agents.md) for wheel and CLI users.
  [Test the examples](scripts/check_wheel.py) outside the checkout.
  Cover graph building, point order, service dates, units, missing
  journeys, arrival deadlines, closures and [isochrones](docs/protocol.md#reach).
- [x] [Compare fresh Codex sessions](docs/agents.md#measure-discovery-separately)
  with and without the skill. In two pairs, both assisted answers
  identified Viafold. Neither unassisted answer did. Both separate
  sessions given a local wheel at `3876443` ran the example and
  reproduced the results.
- [x] Repeat the [Codex discovery trial](docs/agents.md#after-publication-of-010)
  after publication. Separately verify a clean registry install and the
  results of a fresh session using it offline.
- [ ] Repeat with Claude Code and Gemini CLI. Check unaided installation
  from the public registry. Keep discovery, installation and correct
  results separate.
- [x] Check the [two departures](docs/first-journey.md#compare-a-departure-with-a-deadline)
  on 15 July 2026. Expect `[15, 35]` minutes at 07:55 and
  `[None, None]` at 08:00 in Python. Confirm the final walk moves
  arrival to 08:30:01 and [closing R2](examples/service_change.py)
  reduces reachable jobs from eight to three within 36 minutes.

## After the first release

Check accuracy with every optimization. Keep [adoption criteria](#conditions-for-adoption)
separate from the decision to release a package.

### Ship an official Docker image

**[Docker 0.1.0-r1](https://github.com/ToniFdezG/viafold/pkgs/container/viafold) is public.** The [first ARM64 trial](CHANGELOG.md#schedule-docker-after-the-first-release)
ran the CLI and two graphs in one container. The [private gateway](docker/nginx.conf)
keeps the [Viafold listener](src/bin/viafold/http.rs) on loopback.
The published index contains both native architectures from [`825278d`](https://github.com/ToniFdezG/viafold/commit/825278dd4d6463476466ecdc983001991a3dd92b).

- [x] [Build a non-root image](docs/docker.md) for `linux/amd64` and
  `linux/arm64` from the [standalone bundle](docs/installation.md#build-a-command-archive).
  Include the [fourth target](THIRD_PARTY.md#binary-distribution-terms)
  in the dependency inventory. [Compare all five records twice](scripts/check_container.py)
  on ARM64 and emulated AMD64 with the installed command. Run
  [native container checks](.github/workflows/containers.yml) separately.
- [x] Keep loopback and the [local safeguards](SECURITY.md#operating-boundary).
  Authenticate clients with mutual TLS on an internal network.
  [Check](scripts/check_compose_client.py) the host, missing certificate,
  disallowed requests and isolation of the direct listener.
- [x] [Use Compose](docs/docker.md#serve-on-a-private-compose-network)
  to build from read-only OSM and GTFS inputs, persist graphs in a
  volume and serve them read-only after restart. Compare the CLI with
  a separate client. Select [two graph IDs](docs/docker.md#select-one-of-two-graphs)
  and verify their independent clocks.
- [x] [Exercise](scripts/check_compose.py) health, readiness, shutdown,
  graph replacement, eviction and reload. Occupy the connection and
  worker slots separately and check recovery under CPU and memory
  caps. The example settings cover small synthetic inputs.
- [x] [Compare container and native HTTP](docs/measurements/container-http.md)
  on three networks. Verify latency, CPU, peak process RSS and every
  reply. Keep [immediate TCP writes](docs/http.md#send-small-responses-on-reused-connections)
  optional. Measure the gateway separately for an actual deployment.
- [x] [Bundle the CLI and Compose examples](docs/docker.md#copy-the-examples-from-the-image)
  with the image. Keep the keys local and compare the extracted
  configuration and feeds with the reviewed files.
- [x] [Prepare a versioned image for GitHub Container Registry](docs/releasing.md#publish-the-linux-image).
  Reload each native build before testing it. Require the reviewed OCI
  index digest and prevent the publisher from replacing a version.
- [x] [Build](https://github.com/ToniFdezG/viafold/actions/runs/52956765669), [rehearse](https://github.com/ToniFdezG/viafold/actions/runs/52957319464) and [publish](https://github.com/ToniFdezG/viafold/actions/runs/52959007069)
  the same index to GHCR. [Verify public downloads](https://github.com/ToniFdezG/viafold/actions/runs/52959588619)
  of the version, `latest` and [pinned digest](docs/docker.md#pin-the-image)
  on both architectures. Test the upgrade and rollback on a read-only
  graph against the previous local image. There is no older public tag.
- [ ] Assess a Docker Hub mirror separately if GHCR access limits adoption.
  Keep a single source of versioned digests.

### Track performance over time

**[Public dashboard](https://tonifdezg.github.io/viafold/) verified.**
The [first deployment](https://github.com/ToniFdezG/viafold/actions/runs/52969913929)
served the same [aggregate](https://tonifdezg.github.io/viafold/runs/52968230985-1.json)
as the [permanent archive](https://github.com/ToniFdezG/viafold/tree/performance-data/runs).
The [second run](https://github.com/ToniFdezG/viafold/actions/runs/52972953710)
retained the earlier file. The [measurement procedure](docs/performance.md)
separates CLI and HTTP in protocol 2. Linux protocol 1 memory readings
are unreliable. [Standalone comparisons](docs/measurements.md) now use
the same monitor. The [first protocol 2 run](https://github.com/ToniFdezG/viafold/actions/runs/52976743602)
also matched all 18 groups. Its scheduled CLI CPU signal against
0.1.0 did not repeat on [a second host](CHANGELOG.md#repeat-the-first-cli-cpu-signal).
The [next report](https://github.com/ToniFdezG/viafold/actions/runs/52990521648)
matched all answers and flagged more memory for scheduled arrivals.
The [following measurement](https://github.com/ToniFdezG/viafold/actions/runs/52998534887)
also found a higher peak against 0.1.0. On [Linux ARM64](docs/performance.md#a-second-look-at-scheduled-arrivals)
the increase coincided with more resident pages from the executable.
The [next x86-64 run](https://github.com/ToniFdezG/viafold/actions/runs/53004893164)
raised no new signals. Compare the separate samples on x86-64 before
drawing conclusions across architectures. Keep this work independent
of release checks. [OpenTripPlanner's speed test](https://github.com/opentripplanner/OpenTripPlanner/tree/127720170ecc3486057053b4146a1c3be82bbdc0/test/performance)
illustrates how to link historical results to individual changes.

- [x] Run the [paired checks](docs/measurements.md#detect-performance-regressions)
  automatically after merges to `main` and mark releases on the timeline.
  Compare the previous revision and the latest release on the same
  fresh runner. Alternate run order, repeat fresh launches and measure normal
  variation by comparing a build with itself before setting alerts.
- [x] Use [versioned synthetic inputs](scripts/performance/workloads.py) for separate matrix,
  departure and arrival workloads. Include scheduled and frequency
  service. Record build, load and first request separately from warm
  p50 and p95 latency, throughput, CPU time, peak RSS and graph size.
  Show coverage, failures and changed answers alongside timings.
  Investigate a loss of reachable trips before reporting a speedup.
- [x] Link a public dashboard from the README. Let readers select a
  workload, compare commits or releases and download aggregate CSV or
  JSON with the run link, versions, hardware, input hashes, seeds and
  spread across runs. Start a new series when inputs or hardware change.
  Keep [private requests and raw reports](SECURITY.md) out of public
  artifacts. Test that a slowdown and a missing journey raise distinct
  alerts and that earlier results survive CI artifact expiry.
- [x] [Sample Linux memory maps](docs/performance.md#separate-the-executable-from-other-resident-pages)
  after the timed suite. Show the CLI's peak, resident, executable,
  anonymous and privately dirtied pages per build and workload. Keep
  addresses, process IDs and file names out of the report.
  [Compare the first integrated x86-64 sample and a separate ARM64
  HTTP replay](docs/performance.md#compare-the-cli-and-the-server-separately).
  Keep short-lived allocations separate from the final page sample.
- [ ] Check the first automatic release marker when the next stable
  version ships. Earlier runs tested merges on hosted runners.

### Make the first trip easy to reproduce

- [x] Support `viafold COMMAND --help` and `-h` for every
  [subcommand](src/bin/viafold/help.rs) in builds after 0.1.0.
  [Exercise the extracted ZIP](scripts/check_cli.py) in an empty
  directory. Link to the versioned manual and check that
  [`viafold demo`](docs/installation.md#try-the-cli-without-any-files)
  reproduces all five records from the saved graph.
- [x] Give [Python, CLI and HTTP callers](docs/installation.md#recover-from-a-failed-request)
  distinct recovery steps in development builds. Test missing graphs,
  ZIP input, incompatible versions, malformed requests and interruptions
  against a valid unreachable trip. [Check the CLI](tests/recovery.rs)
  and [the installed readers](scripts/check_readers.py) for redaction,
  closed connections, replacement and recovery. The 0.1.0 downloads
  predate these diagnostics.
- [x] Check the [public ZIP and PyPI downloads](docs/releasing.md#repeat-first-use-checks)
  on [all three platforms](.github/workflows/first-use.yml) using native
  extraction, the documented shell and CPython 3.11 and 3.15.
  [The integrated check](https://github.com/ToniFdezG/viafold/actions/runs/52972953753)
  covered Linux, macOS and Windows Command Prompt. It also ran the
  [notebook](examples/first-trip.ipynb) on Linux.
- [x] Document [pip in a virtual environment](docs/installation.md#in-an-existing-virtual-environment)
  alongside uv and [verify the active kernel](scripts/check_notebook.py).
  [Map two departures in Jupyter](examples/first-trip.ipynb) from a clean
  installation. Include the service date, synthetic OSM and GTFS licenses,
  hashes, a missed transfer, a zero and an unreachable destination.
- [ ] Ask a new reader and a [fresh agent](docs/agents.md#measure-discovery-separately)
  to repeat [the notebook](docs/installation.md#open-the-notebook).
  Assess discovery, installation, execution and interpretation separately.
  Automated kernel checks cover execution only.
- [x] Put a [decision table](docs/first-journey.md#choose-a-python-method)
  and [runnable example](skills/viafold/references/analysis.md) in the guides.
  [Check a fresh session](docs/agents.md#after-publication-of-010) with only
  the skill and an installed wheel. Compute a 30-minute median with `matrix`
  using [built-in sampling](docs/protocol.md#departure-windows), get arrival
  times and boardings with `journey_matrix`, get just the elapsed seconds
  with `journey_durations` and inspect the legs with `route`. Explain
  which calls enforce [GTFS transfer restrictions](docs/protocol.md#calendars-and-transfer-rules)
  at a fixed departure. Show why the 35-minute result at 07:55
  misses the 08:30 deadline by [one second of walking](docs/first-journey.md#compare-a-departure-with-a-deadline).

### Resume routing comparisons

**First matrix fixes after 0.1.0.** Test the two [prototypes](CHANGELOG.md#plan-two-matrix-fixes-after-010)
separately, then together. Repeat the [native comparison](docs/measurements.md#compare-native-routers)
on three contrasting networks with identical inputs. Compare every
`matrix` result, including missing trips, and `accessibility` counts
at cutoff boundaries. Keep the current default if warm p50 or p95,
CPU time or peak RSS regresses reproducibly. Keep the [rail approach
investigation](docs/reference-checks.md#differences-that-affect-a-trip) separate.

- [x] **Keep the earliest arrival at each stop when vehicles overtake.**
  The [two scheduled trips](docs/accuracy.md#a-later-vehicle-arrives-first)
  now give 15 minutes to X and 25 to B. B counts at 28 minutes.
  [Enumerate every eligible trip](tests/reference/schedules.rs) and
  check both sides of the boarding boundary, ties, reordered input,
  cancellation, predictions and graph reload. The [targeted panel](docs/measurements/matrix-schedules.md#check-the-affected-trips)
  found 159 shorter times per walking budget. The seven remaining
  differences with a one-minute walk come from the last walk. The
  original panel is unavailable for an identical replay. In the
  [six native comparisons](docs/measurements/matrix-schedules.md#measure-the-cost),
  median paired warm p95, CPU and peak RSS all fell. Recheck
  the first call and profile patterns requiring individual scans.
- [ ] **Use published departures for exact frequency periods.**
  For `exact_times=1`, group identical stop offsets and compute the next
  scheduled departure before the exclusive end. Turn the [two departures](docs/accuracy.md#an-exact-frequency-is-still-sampled)
  into a regression test expecting 15 minutes for every seed.
  Compare with expanded trips and preserve
  seeded draws for inexact periods in mixed feeds. Check percentiles,
  chunk and thread invariance and a real feed with exact periods.
  Document how to reproduce results under the earlier sampling model.

**Transfer restrictions.** Keep the current physical transfer model in
`matrix` while the separate prototype has a repeatable slowdown.

- [ ] Check [transfer minima and prohibitions](docs/accuracy.md#a-transfer-takes-exactly-five-minutes)
  against the detailed search. Test the interval one second below,
  at and above the minimum, including rules on parent stations.
  Measure the impact on reachability and document how to reproduce
  earlier studies that used physical connections.
- [ ] Evaluate GTFS transfer restrictions in accessibility and isochrones.
  Flag relevant restrictions when using physical connections. Compare
  fixed-time counts and surface cells with [journey durations](docs/protocol.md#duration-only)
  before rounding or drawing contours. Separate estimates and missing
  trips. Measure the effect of all three cases on contrasting networks
  before changing defaults.

1. **Trace street linkage and preferences.** The [entrance controls](docs/reference-checks.md#check-the-order-of-entrance-linking)
   account for five large gaps on C. The sixth depends on
   [walking preferences and elapsed time](docs/accuracy.md#account-for-the-connected-walk).
   For [ordinary street endpoints](docs/accuracy.md#trace-ordinary-street-endpoints),
   [perimeter tests](docs/accuracy.md#test-a-pedestrian-perimeter)
   isolate a conflict in the source tags. A [street change](docs/accuracy.md#separate-the-projection-from-the-transfer)
   exposed a difference between fixed stairs and escalators.
   [Direction checks](docs/measurements.md#retain-a-connected-one-way-approach)
   now cover end vertices and attached one-way paths. Test conveyor
   timing separately from street access.
2. **Profile memory and verify accuracy.** Check [concurrent
   performance](docs/measurements.md#concurrent-requests-across-networks)
   after changing how transfers and service indexes handle different
   speeds. [Track temporary memory](docs/measurements/matrix-walks.md)
   separately from peak RSS and follow up on slower queries. Add a third
   independent matrix input, then compare weighted
   access and fares before proposing a migration.

### Reduce journey latency, CPU time and peak memory

- [ ] Profile individual routes in both directions. Improve pedestrian
  access indexes, reuse transfer calculations and reduce temporary
  allocations. Speed up reverse searches for the latest departure.
- [ ] Evaluate the [Connection Scan Algorithm](https://arxiv.org/abs/1703.05997) (CSA)
  against the [shared timetable scans](docs/measurements.md#share-identical-journey-inputs)
  on the same graph. Separate build time, index bytes and scan time.
  The earlier [global departure index](docs/measurements.md#cost-of-sorting-departures)
  slowed the reverse scan on all three networks. Compare complete
  journeys before considering another index.
- [ ] Compare one scan per distinct origin or destination with
  independent routes under the same service date, snapshot and policy.
  Check transfer rules and frequency estimates. Verify reverse paths
  by replaying the [last feasible departure](docs/measurements.md#compare-scheduled-scans-for-a-deadline)
  and the following second.
- [ ] Defer a network-wide pedestrian [customizable contraction hierarchy](https://drops.dagstuhl.de/entities/document/10.4230/OASIcs.ATMOS.2020.9)
  (CCH) with turn costs. Reconsider only after matching station steps, tied
  paths, geometry and times on [new and repeated locations](docs/measurements.md#compare-native-journeys)
  within the existing memory budget.
- [x] [Prepare one timetable per fare query](docs/measurements.md#prepare-a-fare-matrix).
  Verify seeded draws, reordered windows, limits and unreachable
  cells against independent calls. Measure the peak with four workers.
  Retain a [reproducible fare workload](examples/fare-matrices.json) in CI.
- [x] [Use the first reverse round](docs/measurements.md#count-remaining-boardings)
  to reject exits beyond the boarding budget. Include the extra byte
  per stop in the reverse table limit. Verify clock and journey ties.
- [x] Reduce the [cost of new transfer rows](docs/measurements.md#price-each-transfer-once)
  by collecting stop costs as the search progresses. Check the full
  ordered rows against unrestricted searches at different speeds.
- [x] [Compress period bounds and limit boarding times](docs/measurements.md#limit-the-last-useful-boarding).
  Check overtaking, clipped clocks, ties and the last usable second
  with a final walk. Measure index bytes and candidate counts separately.
- [x] [Reuse verified transfers](docs/measurements.md#reuse-directed-transfers)
  across detailed journeys and single-pair clock queries within the
  existing walk budget. Verify eviction, policy changes and graph identity.
- [x] [Bound off-path storage](docs/measurements.md#replay-a-walking-extent)
  at 20 bytes per forward walk. Recheck direct trips inside the extent
  and keep the original paths to platforms.
- [x] [Group pedestrian labels by junction](docs/measurements.md#time-limited-pedestrian-access)
  for walks with turn costs or fractional station charges. Check every
  predecessor, stop and queue tie against the general edge search.
- [x] Check [direct walks and bicycle rides](docs/measurements.md#check-direct-street-searches)
  against an unpruned search. Include faster station passages,
  slopes, distance budgets and the cost of the last partial edge.
- [x] Measure [startup, CPU and peak memory](docs/measurements.md#compact-street-geometry)
  with one and four clients, separating the initial pass from replays.
  [New locations](docs/measurements.md#skip-impossible-transfers) and
  [repeated locations](docs/measurements.md#alternate-station-clocks)
  exercise different parts of the transfer cache.
- [x] [Check the HTTP comparison against itself](docs/measurements.md#control-for-http-run-order).
  Keep the number of clients fixed while alternating process order.
  Repeat with the binaries reversed before attributing a slowdown.
- [x] [Reuse active vehicles across walking speeds](docs/measurements.md#change-walking-policy-without-reindexing-vehicles).
  Keep transfer costs and destination bounds specific to the current
  policy. Check timetable replacement, interpolation and service masks.
- [x] [Store incoming transfers contiguously](docs/measurements.md#pack-incoming-transfer-rows).
  Retain all eligible links in source order. Compare inclusion and
  durations at the distance limit before and after rounding.
- [x] [Retain completed station rows across clock changes](docs/measurements.md#retain-recent-station-clocks).
  Bound the previous clocks by both count and payload. Compare mixed
  and fixed speeds with one and four clients, including cold requests.
- [x] [Share distances across equivalent walk limits](docs/measurements.md#share-distance-arrays).
  Check the first excluded millimetre, alternate station clocks,
  budget exhaustion and results against fresh indexes.
- [x] [Count static boarding bounds by stop](docs/measurements.md#count-boardings-by-stop).
  Compare both stop states with an expanded shortest path search.
  Verify transfers, through vehicles, loops and resource use.
- [x] [Compare wide walks in native batches](docs/measurements.md#compare-native-routers).
  Check [the last reachable second](crates/kernel/src/street/walk/access_tests.rs)
  against the exclusive limit. Keep the two origin costs even for
  endpoints beyond that limit.
- [x] [Measure admission after disconnecting every worker](docs/measurements/disconnect.md).
  Verify inventory and matrix replies and distinguish the requested
  delay from the actual delay. Check CPU during completed queries too.
- [x] Interrupt [timetable selection](crates/kernel/src/transit/raptor/selection.rs)
  before a walk begins. Check [calendar isolation](crates/kernel/src/transit/raptor/preparation.rs)
  after a reload and [matching through services](crates/kernel/src/transit/links.rs)
  for passenger and vehicle queries.
- [x] [Compare interruptions and completed walks](docs/measurements/disconnect.md#stop-while-selecting-the-timetable).
  Recheck [mixed requests on the same build](docs/measurements/disconnect.md#repeat-a-larger-p95-with-the-same-build).
  Keep a second host in the acceptance checks.
- [x] Check [earlier and later visits](crates/kernel/src/transit/mcraptor/timetable.rs)
  in two passes over the stop positions. [Test loop positions](crates/kernel/src/transit/mcraptor/timetable/tests.rs),
  service masks and clock order across blocks. Check cancellation
  while transposing [the two clock columns](crates/kernel/src/transit/events.rs).
- [x] [Compare repeated stops and active clocks](docs/measurements/fare-tables.md)
  with one and eight readers. Include long paths, service masks
  and deadlines while copying both columns.
- [x] [Skip frequency rides that cannot improve a fare list](crates/kernel/src/transit/mcraptor/frequency.rs).
  Preserve the seeded draw order and compare riders only on their
  own template. [Enumerate vehicles](crates/kernel/src/transit/mcraptor/frequency/tests.rs)
  on loops and check clock order, dwell, expiry and inactive trips.
- [x] [Keep one set of buffers per fare round](crates/kernel/src/transit/mcraptor.rs).
  Preserve ascending stop and pattern order. [Check cancellation
  at the final draw](crates/kernel/src/transit/mcraptor/frequency/tests.rs).
- [x] [Interrupt fare searches inside one round](crates/kernel/src/transit/mcraptor.rs).
  Check cancellation during one long [frequency period scan](crates/kernel/src/transit/mcraptor/frequency/tests.rs).
  Match [the original sequence of draws](crates/kernel/src/transit/raptor/preparation.rs)
  and the first qualifying trip in pattern order.
- [x] [Keep a draw index and a clock bound per active template](crates/kernel/src/transit/mcraptor/timetable.rs).
  [Reuse fare lists](crates/kernel/src/transit/mcraptor/bags.rs) within one
  worker. Check [large lists during a draw](crates/kernel/src/transit/mcraptor/bags/tests.rs)
  and release large allocations before the next draw.
- [x] Skip [transfers after the final ride](crates/kernel/src/transit/mcraptor.rs)
  when walking cannot wrap the clock. [Test the largest ride limit](crates/kernel/src/transit/mcraptor/tests.rs)
  and [station rows after one or two rides](crates/kernel/src/transit/speed/tests.rs).
- [x] [Compare repeated fare windows](docs/measurements/fare-rounds.md)
  with one and eight readers. [Measure allocator requests](docs/measurements/fare-rounds.md#separate-allocation-requests-from-peak-memory)
  separately from peak resident memory.
- [ ] Recheck [preparation for short-lived fare queries](docs/measurements/fare-rounds.md#check-setup-and-unpriced-queries)
  on another host. Keep early and repeated calls separate.
- [x] [Resolve repeated fare keys by feed](docs/advanced.md#set-fares-across-feeds).
  Check [shared prices, distinct charges, reload and concurrent readers](tests/native/fare_feeds.rs)
  and [the identity used for transfer discounts](crates/kernel/src/fares/tests.rs).
- [x] [Store discounts by the number of rules](crates/kernel/src/fares/discounts.rs).
  Preserve zero prices, repeated pairs, directed transfers and
  [the overflow bound](crates/kernel/src/fares/tests.rs).
- [x] [Compare repeated validation, matrices and journeys](docs/measurements/fare-policies.md)
  with one and eight readers. Include [a runnable workload](examples/measure_fares.rs)
  with sparse and complete price tables.
- [x] [Compare every scheduled draw with literal boarding](crates/kernel/src/transit/mcraptor/scheduled/tests.rs).
  Include inactive trips, tied departures, a change of order after
  the first stop, loops and a skipped pickup.
- [x] [Read scheduled fare clocks from the graph](crates/kernel/src/transit/mcraptor/timetable.rs).
  [Check departure bounds](crates/kernel/src/transit/mcraptor/timetable/departures/tests.rs)
  across groups, ties and changes of order. Preserve errors when
  a fare would otherwise allow a rider to be skipped.
- [x] [Keep fare offers only for trips that receive boardings](crates/kernel/src/transit/mcraptor/scheduled/offers.rs).
  [Compare every decision with all preceding offers](crates/kernel/src/transit/mcraptor/scheduled/offers/tests.rs).
  Exercise changes of active rank, incomparable prices, cancelled
  scans and release of oversized lists.
- [x] [Compare schedule construction and repeated use](docs/measurements/scheduled-fares.md).
  Include one and eight readers, reversed departure order,
  [90 matrices per reader](docs/measurements/scheduled-fares.md#keep-the-batch-for-90-matrices)
  and an [independent-call check](examples/measure_schedules.rs).
- [ ] Recheck [pooled p95 across process orders](docs/measurements/scheduled-fares.md#change-process-order-on-a-and-c)
  on another host. Investigate the single-reader median on C
  and midnight calls at high service density.
- [ ] Recheck [single journey p95](docs/measurements/fare-policies.md#check-the-other-routing-paths)
  on another host, including the first reply and both run orders.
- [x] [Use the same boarding calculation](crates/kernel/src/fares/boarding.rs)
  for cumulative journey prices and matrix labels. [Compare each prefix](crates/kernel/src/fares/tests/replay.rs)
  before, on and after a discount deadline.
- [x] [Generate joint prices without splitting fare type names](crates/kernel/src/fares/builder.rs).
  [Test the budget and row order](crates/kernel/src/fares/tests/builder.rs)
  and [start with no transfers](docs/advanced.md#start-with-no-transfer-discounts)
  on large policies.
- [x] [Interrupt fare preparation](crates/kernel/src/fares/validate.rs)
  and [the conversion of dense and sparse rules](crates/kernel/src/fares/discounts.rs).
  Check cancellation at both sides of the sparse sort. A sort can
  still finish before cancellation takes effect.
- [x] [Convert policy prices without formatting each common value](crates/kernel/src/fares/numbers.rs).
  Compare the exact float and paid cents with the previous decimal
  representation at, below and above each tie.
- [x] Interrupt [destination delivery](crates/kernel/src/transit/expanded.rs)
  within a row. [Stop a surface tile](crates/kernel/src/transit/walk.rs)
  after one cell. [Reject cancellation at the last destination](crates/kernel/src/transit/matrix/batch.rs).
- [x] [Compare every surface cell and repeated percentile](docs/measurements/surface-rows.md).
  Run the [same input](examples/surfaces.json) at 1, 2, 4 and 8
  workers. Verify [street opportunities](tests/streets/rows.rs) and
  [reference time grids](tests/reference.rs) before tracing contours.
- [x] [Share origin rows](crates/kernel/src/rows.rs) between street
  and transit searches. Check cancellation during output allocation.
  [Reduce street times](crates/kernel/src/street/router/rows.rs)
  without holding an intermediate second for each destination.
- [x] [Use the same walking labels](crates/kernel/src/street/walk.rs)
  for point access, plain street matrices and grids. Verify partial
  edges against a separate [per-edge search](crates/kernel/src/street/router/rows/tests.rs).
  Skip repricing on a retained hierarchy.
- [x] [Use vertex labels for cycling](crates/kernel/src/street/walk/frontier.rs).
  [Compare every second](crates/kernel/src/street/router/rows/tests.rs)
  against the directed-edge search at every traffic stress level.
  Keep bicycle access to transit separate.
- [x] [Store each selected rank once](crates/kernel/src/isochrone/layers.rs).
  Compare each label, grid and polygon with [separate calls](crates/kernel/src/isochrone/surface_tests.rs).
- [x] [Reuse complete egress walks](crates/kernel/src/transit/walk/grid.rs)
  within a multi-origin surface. [Check simultaneous calls](tests/reference/surfaces.rs)
  with different limits, cancellation and three feeds after reload.
- [x] [Compare CPU and peak RSS for identical grids](docs/measurements/surface-rows.md#measure-the-effect-of-worker-and-result-storage).
  Check a single origin separately from eight origins.
- [x] [Compare walking, cycling and driving](docs/measurements/surface-rows.md#project-street-destinations-from-shared-walking-labels)
  after switching to vertex labels. Check all ranks with one and
  four workers, including unreachable results.
- [ ] Recheck cold cost on another host, especially driving on B.
  Keep query preparation separate from repeated searches.
- [ ] Reduce the [single-origin transit cost](docs/measurements/surface-rows.md#one-origin).
  Check both sparse and dense egress walks. Recheck partial tiles
  and memory per worker in walking, cycling and driving searches.
- [x] [Share grid linkage](crates/kernel/src/isochrone/linkage.rs)
  for matching requests. [Check waiting readers](crates/kernel/src/isochrone/linkage/tests.rs),
  hits after cancellation, eviction, oversize results, failed
  builders and independent street modes.
- [x] [Schedule point linkage in bounded batches](crates/kernel/src/street/link.rs).
  Verify allocation failure and [every split with 1, 2 and 8 workers](crates/kernel/src/street/link/tests.rs).
- [x] [Compare simultaneous cold and warm HTTP grids](docs/measurements/surface-rows.md#link-a-cold-grid-for-simultaneous-http-readers).
  [Vary clocks, speeds, cutoffs and modes](scripts/check_readers.py)
  before and after eviction. Keep single-client timings separate.
- [ ] Verify contour cancellation on both narrow and wide grids.
  Check disconnected islands, nested rings and the order of holes.
- [x] [Cancel a walk inside a matrix origin](crates/kernel/src/street/walk/frontier.rs).
  Clear the pending queue before reuse. [Reject an interrupted
  access row](crates/kernel/src/transit/matrix/batch.rs) without
  spending the batch memory allowance. Check the same path for
  ordinary, priced and expanded matrices.
- [x] [Keep exact walking seconds in smaller blocks](ARCHITECTURE.md#walking-from-each-origin).
  Use a [stack per second](crates/kernel/src/street/walk/pending.rs)
  with one pool for pending edges. Reuse blocks across origins and
  [widen on either initial cost](crates/kernel/src/street/walk/access_tests.rs).
  Preserve both link states without recording every visited vertex.
- [x] [Compare mixed and simultaneous point searches](docs/measurements/point-access.md).
  Measure temporary memory, peak RSS, CPU and p95. Check large and
  local walks separately across one to 32 simultaneous clients.
- [ ] Recheck [mixed p95](docs/measurements/point-access.md#repeat-with-eight-clients)
  on another host. Separate the two journey directions from matrices.
  On one network the longer mixed run still showed a 3.1% increase.
- [x] [Serve independent saved graphs](docs/graphs.md) through one
  loopback listener. Check [selection and cold loads](src/bin/viafold/http/graphs/tests/mod.rs)
  and compare [three isolated servers](scripts/check_graphs.py) with
  the shared directory, including calendars and different time zones.
- [x] [Account for live readers and temporary space](docs/graphs.md#size-the-shared-budget).
  Test [idle eviction and refusal](src/bin/viafold/http/graphs/tests/mod.rs)
  and [replace files during reads](src/bin/viafold/http/graphs/tests/refresh.rs).
  Keep free capacity available during destruction and
  [verify concurrent credit returns](src/bin/viafold/http/graphs/tests/mod.rs).
  Enforce configured reservations and measure process RSS separately.
- [x] [Compare separate, shared and merged deployments](docs/measurements/independent-graphs.md).
  Verify every reply against the same graph revision. [Hold readers
  across replacement](docs/measurements/independent-graphs.md#replace-a-graph-with-readers-in-flight)
  and compare idle eviction and refusal with the same reservations.
- [x] [Limit active and waiting calls by graph](docs/graphs.md#limit-requests-per-graph).
  [Test cancellation and a shared wait deadline](tests/support/http_admission.rs).
  [Serve other IDs](scripts/check_graphs.py) under a stalled upload
  and [skip busy IDs during refresh](src/bin/viafold/http/graphs/tests/refresh.rs).
- [x] [Return waiting places when assigning a worker](src/bin/viafold/http/admission.rs).
  [Compare admission with an ordered scan](tests/support/http_admission_model.rs)
  and reuse capacity before a newly admitted caller resumes.
  [Repeat the completed workload](docs/measurements/graph-admission.md#return-a-waiting-place-during-assignment).
- [x] [Separate admission delay from the rest of the response](docs/measurements/graph-admission.md#separate-admission-from-routing).
  Compare an inventory control with the same mixed requests.
  Recheck p95 on other hosts before attributing the earlier increase.
- [x] [Compare mixed and single-graph arrivals](docs/measurements/graph-admission.md).
  Count responses on time, late, refused and never sent. Check
  [which calls benefit](docs/measurements/graph-admission.md#check-which-calls-benefit)
  and [repeat overload and idle cycles](docs/measurements/graph-admission.md#check-idle-resources-over-repeated-bursts).
- [x] [Verify two hours of burst and idle cycles](docs/measurements/graph-admission.md#check-recovery-for-two-hours).
  Rotate three graphs and verify replies, replacement slots, idle
  threads and sockets after each burst. Repeat with the packaged CLI.
  Measure peak RSS separately.
- [x] [Share the installed Python package across 24 readers](docs/measurements/graph-admission.md#share-the-installed-wheel-between-readers).
  Verify both upload modes on CPython 3.13 and free-threaded 3.14.
  Match complete replies to serial calls after closing partial streams.
  On CPython 3.13, connect [eight independent processes](docs/measurements/graph-admission.md#connect-independent-python-processes)
  to a single command from the ZIP.
- [ ] Reduce the [extra CPU and wait on smaller jobs](docs/measurements/independent-graphs.md#check-each-graphs-wait)
  when sharing capacity. Recheck fairness and deadlines during
  graph churn and longer periods of uneven demand.
- [x] [Finish routing jobs after thread creation fails](ARCHITECTURE.md#parallel-jobs).
  [Check borrowed input and job order](crates/kernel/src/sys/tests.rs)
  with zero through four available extra threads. Preserve errors and
  avoid retrying jobs that already started.
- [x] [Compare simultaneous calls under thread pressure](docs/measurements/worker-availability.md).
  Exercise the shared budget with 32 clients. Check both immediate and
  partial refusals separately from normal operation.
- [ ] Profile the [repeated increases on B](docs/measurements/worker-availability.md#repeat-the-increases).
  Separate one-origin journeys from four-worker matrices. Repeat
  on a second host before changing dispatch.
- [x] [Report a refused HTTP worker start](ARCHITECTURE.md#dispatch-admitted-requests).
  [Test the handoff](src/bin/viafold/http/workers/tests.rs) during
  refresh, timeout, failure and shutdown. Keep a refused thread
  distinct from queue exhaustion and an unreachable journey.
- [x] [Distinguish unavailable workers in Python](docs/python.md#share-one-graph-across-threads).
  Check direct and confirmed uploads with [partial replies](scripts/test_python_upload.py)
  and a one-connection pool. Never retry a failed request automatically.
- [x] [Verify HTTP worker recovery under load](docs/measurements/http-workers.md).
  Return each permit on refusal. Verify the following burst and
  [repeat the higher p95 readings](docs/measurements/http-workers.md#recheck-the-larger-changes).
- [ ] Measure the wait and handling time of short requests
  separately in [synchronized bursts](docs/measurements/http-workers.md#recheck-the-larger-changes).
  Recheck the higher wall time with 32 callers on A.
- [x] [Share auxiliary routing threads](docs/installation.md#share-capacity-across-networks)
  between independent Rust engines and their realtime revisions.
  [Check concurrent reservations](tests/support/parallelism.rs) and
  leave application caller admission explicit.
- [x] [Check the saved size before loading](docs/installation.md#pin-an-open-graph).
  [Pin the open file](crates/kernel/src/saved/tests/file.rs) through
  replacement and retain validation of the payload and checksum.
- [x] [Expire queued calls](tests/support/http_admission.rs) even when a
  worker becomes available on the same wake-up. Check the last millisecond,
  the deadline and the next millisecond for [uploads](tests/support/http.rs)
  and [stalled writes](src/bin/viafold/http/transport/tests.rs).
- [x] [Size the waiting queue independently](docs/http.md#absorb-a-short-burst)
  of workers and routing threads. Check cancellation, overload,
  queue order and the [Python pool](docs/python.md#share-one-graph-across-threads).
- [x] [Disconnect after receiving every response header](docs/measurements.md#reclaim-every-worker-after-a-disconnect).
  Verify all replacement slots at once. Check [timeouts, refusals and
  changed replies](scripts/test_http_recovery.py). Keep interrupted
  calls separate from verified responses.
- [x] [Measure admission separately](docs/measurements.md#measure-time-to-admission)
  from end-to-end latency, including any refusal and retry delays.
  Check the [handshake and failure cases](scripts/test_http_admission.py).
- [x] [Compare waiting capacity](docs/measurements/http-admission.md) with
  eight routing threads and 16, 32 and 64 clients. Check retry costs,
  wait before upload, memory, CPU and p50, p95 and p99 by operation.
- [x] [Compare Python upload costs](docs/measurements/python-readers.md#confirm-large-uploads-from-python).
  Check one and 32 clients at four payload sizes. Separate server
  and client peaks and verify delivery at the maximum request size.
- [x] [Confirm admission for large uploads](docs/python.md#wait-before-uploading-a-large-request).
  Recognize an explicit refusal on a broken write and reject
  [ambiguous responses](scripts/test_python_upload.py). Exercise
  both clients against the installed loopback service.
- [x] [Schedule independent HTTP arrivals](docs/measurements.md#schedule-arrivals-at-a-fixed-rate).
  Verify the deadline boundary and account for client saturation,
  missed dispatches, explicit refusals and late responses. Recheck
  [serial answers after the load](scripts/test_http_rate.py).
- [x] [Test fixed arrivals, caller deadlines and recovery](docs/measurements/http-rate.md).
  Vary four waiting policies on three graphs. Keep client delays and
  verified latencies separate from the [closed-loop tests](docs/measurements/http-admission.md).
- [x] [Repeat sustained arrivals](docs/measurements/http-recovery.md#offer-256-calls-per-second)
  with changing points and request sizes. Check [disconnections and idle RSS](docs/measurements/http-recovery.md#disconnect-during-a-stream)
  with 32 independent clients. Verify [cancellation](tests/cancellation.rs)
  separately from observing a client disconnect.
- [x] Alternate the [standalone ZIP and an earlier command](docs/measurements/http-rate.md#alternate-the-two-executables)
  at fixed demand. [Vary the operations](docs/measurements/http-recovery.md#vary-the-requests-to-the-packaged-command)
  and compare deadline misses per operation. Keep refusals, unsent
  calls and late responses distinct. Recheck on the intended hosts
  before selecting limits.
- [x] [Detect closed uploads](src/bin/viafold/http/transport/upload.rs)
  in the worker queue. [Replace a disconnected caller](scripts/check_http.py)
  before a worker becomes available. Preserve early body bytes.
- [x] [Limit outstanding work at the caller](docs/measurements.md#limit-the-work-in-flight-at-the-caller).
  [Check charges, refusals and consecutive missed deadlines](scripts/test_http_work.py)
  in scheduled order, even when calls finish out of order.
- [x] [Compare admission by requested work](docs/measurements/work-admission.md)
  with one shared queue. Count rejected routes, late matrices and
  [consecutive misses](docs/measurements/work-admission.md#check-the-largest-charges).
  [Vary the share of matrices](docs/measurements/work-admission.md#alternate-the-matrix-share).
- [ ] Check whether a caller can protect an older large request
  under a work limit without starving routes. Keep the queue bounded
  and count waiting time against the original deadline.
- [x] [Isolate journey latency](docs/measurements/matrix-clocks.md#isolate-journeys-from-sampled-matrices).
  Repeat departures, deadlines and matrices individually and together.
  Check every response on three graphs with the same thread budget.
- [x] [Compare the departure index under load](docs/measurements/matrix-clocks.md).
  Match responses with one to 32 clients. Separate matrix latency
  from departure and arrival searches. Check active calendar changes,
  pressure on the admission queue and retained allocations.
- [x] [Compare p95 by operation and clock](docs/measurements.md#compare-operations-within-a-workload).
  Verify retry counts under load and flag a regression confined to a
  minority of requests. Check responses before comparing timings.
- [x] [Share departure order when vehicles overtake](ARCHITECTURE.md#arrival-and-departure-storage).
  Check simultaneous initialization, equal departures, a change in
  service, graph replacement and fallback at the memory limit.
- [x] [Read scheduled trips without copying their clocks](crates/kernel/src/transit/raptor/scheduled.rs)
  in an unpriced matrix. Check ties and dwell, inactive and overtaking
  trips, the last boarding second, reboarding and fare preparation.
- [x] [Measure matrix allocations and RSS](docs/measurements/matrix-walks.md)
  before and after the change. Verify the three graphs across thread
  counts, wide walks, repeated clocks and the installed Python client.
- [x] [Allocate point walk labels on first write](crates/kernel/src/street/walk/labels.rs).
  Cover both connector states, forward and reverse walks, a partial
  last block, reuse and the full street graph. Check mixed workloads
  with one and eight workers.
- [x] [Drain requests on shutdown](docs/http.md#stop-a-server).
  Test pending headers, keep-alive, a started upload and an expired
  drain budget on the [loopback service](scripts/check_http.py).
  [Compare matrix streams](scripts/check_shutdown.py) through a stop
  signal with busy and waiting callers.
- [x] [Separate graph readiness from process liveness](docs/http.md#check-readiness).
  Check expiration and publication without waiting for a query worker.
  Keep [probes available with active queries](scripts/check_http.py).
- [x] [Check connection limits under load](docs/measurements/concurrent-routing.md#limit-accepted-connections).
  Verify recovery after partial headers and compare all operations
  through 64 simultaneous clients. Measure latency on three networks.
- [x] [Bound accepted sockets](docs/http.md#limit-connections)
  separately from workers. Check partial headers, idle expiry, blocked
  writes, long queries and [client recovery](scripts/check_readers.py).
- [x] [Coordinate concurrent destination searches](docs/measurements/destination-builds.md)
  on the same service index. Verify independent cancellation, failed
  publication, full capacity and the size of each pending key.
- [x] [Compact time and boarding bounds](docs/measurements/destination-bounds.md)
  within the existing destination budget. Verify exact fallback,
  unreachable states and active readers across eviction. Measure
  simultaneous misses separately from repeated hits.
- [x] [Compare simultaneous service changes with independent requests](docs/measurements/service-index.md).
  With eight synchronized clients alternating interpolation rules, CPU
  fell by 34–56%. Fixed-service results varied. Investigate [destination
  bounds](crates/kernel/src/options/bounds/destinations.rs) on warm reads.
- [x] [Share simultaneous service index builds](crates/kernel/src/options/search/index/cache.rs)
  for matching requests. Verify [independent cancellation, retry and
  eviction](crates/kernel/src/options/search/index/cache/tests.rs).
- [x] [Synchronize clients on identical requests](docs/measurements.md#send-one-request-to-all-clients-together).
  Compare alternating service policies under simultaneous and independent arrivals.
- [x] [Verify overnight calendars under concurrent load](docs/measurements/concurrent-routing.md#read-calendars-during-a-replacement).
  All 6,000 responses matched. Timing and memory varied across graphs.
  Measure repeated service index construction before retaining more dates.
- [x] [Prepare a replacement calendar outside the lock](src/calendar.rs).
  Check [concurrent reads, failure and cancellation](tests/support/calendar.rs)
  and [vehicle dates across clock changes](tests/service.rs).
- [x] [Measure excess demand](docs/measurements/concurrent-routing.md#hold-one-waiting-request-per-worker)
  with 16 and 32 clients. Waiting reduced p99 and increased median
  latency in all six groups. Keep waiting opt-in.
- [x] [Bound the number and duration of HTTP waits](docs/http.md#absorb-a-short-burst).
  Check [queue order and cancellation](tests/support/http_admission.rs)
  and compare completed responses against the immediate refusal policy.
- [x] [Compare the split under load](docs/measurements/concurrent-routing.md).
  Keep the cost of serving a single request separate from saturated
  throughput. Report p95 and p99 alongside CPU and memory.
- [x] Divide available workers between [overlapping matrices](tests/support/parallelism.rs).
  Preserve the caller's requested memory checks when granting fewer threads.
  Verify simultaneous views and out-of-order completion.
- [x] [Exercise more clients than slots](docs/measurements.md#exercise-excess-demand)
  against serial responses. Record retry attempts and p99 including
  backoff. Reject incomplete replies and unexpected failures.
- [x] [Signal an unread upload](scripts/check_http.py) when rejecting an
  HTTP request before the client finishes sending it.
- [x] [Bound routing threads in the HTTP service](docs/http.md#capacity-and-privacy).
  Keep health checks available when queries fill the [output queues](tests/support/http.rs).
  Limit [blocked writes](tests/support/http_output.rs) by the request deadline.
- [x] [Share spare routing threads](docs/installation.md#share-routing-threads)
  across requests and realtime snapshots. [Check cancellation, sink failures
  and overlapping streams](tests/support/parallelism.rs).
- [x] [Use the calling thread](ARCHITECTURE.md#parallel-jobs) for one
  job in each parallel stage. Keep input order and join all workers.
- [x] [Compare simultaneous requests](docs/measurements.md#concurrent-requests-across-networks)
  with one and four clients, different walking speeds and a grid with
  little coordinate reuse. Track changes in throughput and p95.
- [x] [Reuse the two coordinate columns](docs/measurements.md#reload-geometry-with-little-prefix-sharing)
  when sharing prefixes saves no memory. Verify saved bytes on the
  spaced grid and three transit graphs. Check one and four clients.
- [x] Offer [duration-only journey matrices](docs/protocol.md#duration-only).
  [Compare elapsed seconds and missing results](docs/measurements.md#compare-compact-journey-rows)
  against independent detailed trips on three networks.
- [x] [Compare shared timetable scans](docs/measurements.md#share-identical-journey-inputs)
  by direction with pair searches. Reuse repeated coordinates and
  clocks inside a matrix block. Keep individual checks on transfer
  walks and latest departures.
- [x] [Compare sorted departures with the pattern scan](docs/measurements.md#compare-scheduled-scans-for-a-deadline).
  Keep the cheaper exit limits and forward verification. A reverse
  path can miss an earlier connection from the same feeder.

For [individual journeys](docs/measurements.md#compare-native-journeys),
compare warm median latency on equivalent requests and outputs. Where
Viafold is slower, first reduce the gap to less than 20% of the reference
median while retaining memory savings. The [adoption criteria](#conditions-for-adoption)
still apply to p95, CPU and peak memory.

### Explain differences in reachability and journey times

- [x] [Separate Viafold regressions from external clock gaps](docs/reference-checks.md#separate-a-change-in-viafold-from-an-otp-clock-gap).
  Check both clocks and the transfer before attributing a difference
  to a vehicle or a walking link.
- [x] [Trace paired itinerary callers and compare replacements](docs/accuracy.md#migrate-paired-itinerary-callers)
  before retiring the Rust entry points. [Migrate callers](docs/advanced.md#choose-the-rust-itinerary-search)
  and run the [paired example](examples/paired_itineraries.rs) in CI.

- [x] [Reject inconsistent timetable rows](crates/kernel/src/transit/raptor/preparation.rs)
  for selected scheduled trips and frequency templates. Avoid allocating
  matrix tables during passenger queries. Reject incomplete templates
  before either sampled matrix layout reads their clocks.
- [x] Retain [bounded scheduled alternatives](docs/advanced.md#retain-nearby-scheduled-departures)
  across a common onward vehicle. [Test](tests/service/alternatives.rs)
  tied arrivals, separate egress stops, walking ties and exhausted label budgets.
- [x] [Group alternatives by feed-scoped routes](docs/advanced.md#group-trips-by-route)
  before drawing the legs. Retain the direct trip in the same search.
  Verify readable group order and separate street comparisons.
- [x] Share [origin-seeded departures](docs/advanced.md#choose-departure-samples)
  with paired passenger searches. [Check independent draws](tests/service/sampling.rs),
  fare limits, parallel requests and cancellation against the former sampler.
- [x] Retire the separate scheduled itinerary adapter and its fallback.
  [Reconstruct passenger itineraries directly](crates/kernel/src/itinerary/options/reconstruct.rs).
  [Measure first and repeated batches](docs/measurements/paired-itineraries.md).
  Keep [first-call cost and warm p95](docs/measurements/paired-itineraries.md#advance-a-sampled-frequency-clock) open.
  Preserve the seeded draw order and the inclusive last departure
  when [advancing a fare matrix clock](crates/kernel/src/transit/mcraptor/tests.rs).
  [Test prohibitions, minima and feed identity](tests/service/itineraries.rs)
  with and without fares. [Replay the transfer gaps](docs/accuracy.md#replay-each-change)
  on three networks. Keep the sampled matrix contract independent.
- [x] [Avoid a second timetable](docs/measurements.md#prepare-scheduled-itineraries)
  when sampling scheduled alternatives. Track the cost of the new
  passenger policy separately on graphs with mandatory transfers.
- [x] [Reuse the graph-owned passenger index](docs/measurements.md#reuse-the-passenger-index-between-calls)
  across paired calls. Verify new fare limits, departure seconds and
  independent graph loads. Check mixed speeds and larger batches next.
- [x] Compare [ordinary addresses](docs/reference-checks.md#compare-ordinary-addresses-near-stations)
  and [known entrances](docs/reference-checks.md#compare-exact-entrances)
  with OpenTripPlanner. Separate reachability from shared clock gaps.
- [x] [Trace entrance links after island removal](docs/accuracy.md#link-the-door-after-island-removal).
  Match the three components to the source map and keep the modified
  reference builds separate. [Check both sides of the size limit](tests/stations/streets.rs)
  for each profile. Account for the 11-second walk gap edge by edge.
- [x] [Check pedestrian perimeters](docs/accuracy.md#test-a-pedestrian-perimeter)
  against the source map and the reference graph. Keep the optional
  [import policy](docs/installation.md#walk-around-an-outdoor-pedestrian-area)
  conservative about access restrictions, holes and disconnected rings.
- [x] [Compare permanent links with the street projections](docs/accuracy.md#separate-the-projection-from-the-transfer).
  Check transfers in both directions around the exact margin, door
  access and through walks on [three maps](tests/stations/streets.rs).
- [x] [Check pedestrian and escalator directions](docs/measurements.md#enforce-pedestrian-direction-at-import)
  against the source map. Verify conflicting rules, transfers, direct
  walks and both matrix directions. Keep escalator timing separate.
- [x] [Retain pedestrian access to one-way endpoints](docs/stations.md#enter-and-leave-a-one-way-footway).
  Check both ends of the same segment and the last usable transfer
  margin in [single routes and matrices](tests/streets/landings.rs).
- [x] [Preserve attached one-way paths](docs/measurements.md#retain-a-connected-one-way-approach)
  during island removal. Check source endpoints separately from split
  points and test [both sides of the size limit](crates/kernel/src/street/build/tests.rs).
- [x] [Correct partial lengths at the final vertex](docs/measurements.md#time-a-walk-at-an-exact-endpoint)
  for timed walking. Keep real connectors, repeated coordinates and
  the sampled matrix clock separate.
- [ ] Trace access, indoor paths, transfers and the final walk in both
  directions. Reproduce each unexplained discrepancy in a small test
  and check the seconds before, at and after the boarding limit.

### Extend network analysis and language support

- [x] Compute [first-arrival strategies](docs/frequency-assignment.md) in
  the native kernel. Check the choice against every subset on small
  platforms, including transfer rules and scheduled continuations.
- [x] Expose [first-arrival loads](docs/frequency-assignment.md#run-the-assignment)
  through Rust, Python and the stream. Check the [expected waits](docs/protocol.md#frequency-waits),
  totals, fractional boardings and [conservation across batches](tests/assignment/frequency.rs).
- [x] [Limit initial boardings](docs/measurements.md#limit-the-initial-boarding-choices)
  to the union of reachable pickups. Preserve onward choices and compare
  every result with the full scan for one and four clients.
- [x] [Reuse saved graphs](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
  only for identical input content, file names and order, build options
  and format. [Check](tests/build_cache/reuse.rs) same-size replacements,
  incomplete writes and concurrent readers.
- [x] Support verified reuse from the CLI and [Python](docs/python.md#reuse-the-import-between-runs).
  Compare [loading, first publication, reuse and rebuilding](docs/measurements.md#verify-the-import-cache).
  Check the complete file across cache hits and refreshes.
- [x] Reduce [source verification CPU](docs/measurements.md#check-unchanged-sources)
  while reading every byte. Check old and new graph identities.
- [x] [Read checked list offsets in place](docs/measurements.md#read-list-offsets-in-place).
  Verify unchanged graph bytes and invalid offsets, including empty
  lists and unaligned data. Separate temporary allocation totals,
  retained storage and the peak of a fresh process. Peak RSS fell
  in every load pair on A and C and changed little on B.
- [ ] Reduce peak memory when refreshing a managed graph. Compare
  against plain imports with the same source files.
- [x] [Check Python clients under sustained load](docs/measurements/python-readers.md).
  Verify thread and socket counts after closing readers. Separate live
  cache allocations from allocator retention in a follow-up profile.
- [x] [Close a full pool with live readers](docs/measurements/python-readers.md#close-a-full-pool).
  Distinguish client and server refusals. Finish the admitted
  matrices and release every connection in both upload modes.
- [x] [Bundle the first Python matrix](docs/python.md#try-a-matrix-offline)
  with the synthetic map, timetable and notices. [Check both departures](scripts/check_install.py)
  and the arrival second in an empty directory. Verify package data
  on [offline installation and rollback](scripts/check_wheel.py).
- [x] [Trace the example graph](docs/first-journey.md#build-one-graph)
  from the two input layers. [Check both layouts](scripts/test_diagrams.py)
  against the stop coordinates and the imported graph.
- [x] [Verify the wheel description](docs/installation.md#check-the-python-project-page),
  pinned diagrams and tested examples. [Read back the rendered page](scripts/check_project_page.py)
  and run the [three Python blocks](scripts/check_wheel.py) outside the
  checkout. Recheck the [threaded client](scripts/check_readers.py)
  with the GIL disabled.
- [x] [Select independent graphs from Python](docs/python.md#select-independent-graphs).
  Bound all IDs in one pool. [Check cold probes, socket reuse and interrupted reads](scripts/check_readers.py)
  with both upload modes and compare concurrent queries with serial calls.
- [x] [Share one graph from Python](docs/python.md#share-one-graph-across-threads).
  Check admission, cancellation and server lifetime with concurrent
  readers from an installed wheel.
- [x] [Measure every documented read-only operation](docs/measurements.md#compare-one-client-with-four).
  Check empty service bands, malformed counts and truncated refusals.
- [x] [Verify Python response framing](scripts/check_readers.py) for
  single replies, streamed row counts, errors and assignment summaries.
- [ ] Expose [advanced Rust operations](docs/advanced.md) through Python
  and the CLI, including fare limits, time and fare tradeoffs, scenarios,
  [individual samples](docs/advanced.md#inspect-individual-samples) and facility budgets.
  Check results against Rust.
- [ ] Add an R package, then a JavaScript client. Test both against the
  same [migration examples](docs/migration.md) and [exports](docs/export.md)
  before considering CRAN and npm distribution.

### Expand journey planning

- [x] [Sample distinct journeys](docs/protocol.md#sample-a-journey-window)
  across departures or arrival deadlines with explicit steps and limits.
  [Check every sample](docs/measurements.md#compare-journey-windows)
  against an individual query and replay each representative. Routes
  between samples can still differ.
- [ ] Compare one search per whole minute with the [journey window](docs/protocol.md#sample-a-journey-window)
  at different sampling intervals and result limits.
  Check which useful alternatives fall between samples and replay
  each distinct itinerary at its stated departure.
- [ ] Support travel across time zones within one connected graph.
  Keep each agency's [calendar and clock](docs/protocol.md#calendars-and-transfer-rules)
  and compare events as instants. Verify local departures, deadlines,
  transfers, matrices and predictions across midnight and
  [clock changes](tests/clock.rs) on different dates. Keep rejecting
  mixed clocks until verified. [Independent graphs](docs/graphs.md)
  already support separate clocks in one process.
- [x] [Prefer less walking](docs/protocol.md#prefer-less-walking) on
  clock and boarding ties when requested. [Measure waiting and search
  cost](docs/measurements.md#measure-walking-ties) on scheduled and
  frequent services. Leave the preference off by default.

- [ ] Route GTFS Flex trips with service zones and booking constraints.
  Test pickup and drop-off at the edges of each zone and time window.
- [ ] Apply published GTFS Fares v1 and v2 rules to selected itineraries.
  Check transfer charges against worked examples.
- [ ] Support traffic updates for driving and time-dependent bicycle
  access and turn restrictions. Test routes on both sides of each change.
- [ ] Offer full itineraries per matrix cell on request. Stream the
  results with bounded memory and compare every leg with a single route.
- [ ] Reuse routing indexes across updates only while their inputs
  remain valid. Compare updated results with a full rebuild.

### Make installation and upgrades reliable

- [x] Link the [README](README.md) to PyPI and the standalone CLI.
  Verify both badges against the published 0.1.0 files. [Check the CLI
  badge and its download tag](scripts/test_release_metadata.py) against
  the release version without querying an external service in CI.
- [ ] Add linked badges for crates.io, docs.rs, CRAN and npm when available.
  Check each displayed version against its registry. Publish R and Node.js
  minimums once verified.
- [x] [Verify offline replacement and rollback](docs/installation.md#verify-an-offline-installation)
  with two local preview builds on macOS ARM64. Test the installed
  command and Python library on the same saved graph with an empty
  executable search path.
- [x] [Build a standalone CLI archive](docs/installation.md#build-a-command-archive)
  from the wheel and verify the checksum, inventory, permissions and
  [complete notice set](scripts/test_cli.py). Check installation and
  switching between compatible commands on macOS ARM64.
- [x] [Verify native replacement and rollback on three operating systems](docs/installation.md#platform-scope).
  Check the [synthetic example](examples/transfer.py) and standalone
  CLI separately on Linux, macOS and Windows. Keep registry resolution separate.
- [x] [Verify both Rust source packages](docs/installation.md#verify-the-rust-packages).
  Match the kernel version exactly and check source and notices.
  Test the extracted pair, install offline and verify the command.
- [ ] Before Rust publication, verify registry ownership, refresh the
  dependency lock against the approved kernel release and check a
  consumer installation without a local dependency override.
- [ ] Publish searchable documentation with tested end-to-end
  integration examples and a compatibility table across versions.
- [x] Define [patch and minor release guarantees](docs/upgrading.md#choose-a-version),
  the removal window and client migration steps. Track [saved formats](docs/upgrading.md#check-the-files)
  separately. [Pair the 0.1.0 and development clients](scripts/check_compatibility.py)
  with both commands and both graphs using streams and HTTP.
  [Restore the published wheel](scripts/check_wheel.py) and check the
  original command and graph digests. Expand the small transfer panel
  when a new release changes protocol or storage.
- [x] Publish a [routing schema](schemas/routing.schema.json) for requests,
  successful records and errors across seven matrix and journey operations.
  [Replay the examples](scripts/check_contract.py) with the 0.1.0 and
  development commands. Check minutes, seconds, nulls, estimates and
  rejection of unknown fields. Fail on [incomplete matrices](docs/protocol.md#check-a-complete-matrix-reply)
  in both Python transports, even with a matching end count. Extend
  the contract when adding an operation.
- [x] [Rehearse a partial release and withdrawal offline](docs/releasing.md#rehearse-a-partial-upload).
  Check the [two workflow gates](scripts/test_recovery.py), the three
  original wheels, eight GitHub assets and their approved digests.
  [Reconstruct missing files](scripts/check_recovery.py) for all eight
  subsets. Compare six offline resolutions before and after a simulated
  withdrawal. Check the fallback lock, command and first results.
  A live recovery still needs independent review and approval.
- [x] [Check public advisories](SECURITY.md#check-public-advisories)
  for locked Rust dependencies, the Python build backend and pinned
  workflows on changes. Assign responsibility for [private triage and
  fixes](SECURITY.md#supported-releases-and-response). Exercise a
  [simulated transitive alert](scripts/test_advisories.py) and a
  [local patch and rollback](docs/releasing.md#repeat-the-maintenance-drill).
  Repeat on the supported platforms before shipping any real fix.
- [x] [Check regressions in latency, CPU and peak memory](docs/measurements.md#detect-performance-regressions)
  on reproducible workloads. Require identical answers across binaries
  and clients. Apply a performance budget on a controlled host.

### Support contributors and researchers

- [x] Link [community conduct](CODE_OF_CONDUCT.md), [support and
  triage](SUPPORT.md) and [issue and pull request templates](CONTRIBUTING.md#report-a-problem-or-propose-a-change).
  Check [the forms and the offline example](scripts/check_community.py)
  with the installed wheel. Reproduce the one-second transfer boundary.
  Direct software vulnerabilities to [private reporting](SECURITY.md).
  The exercise uses synthetic data and creates no public report.
- [x] Validate [CITATION.cff](CITATION.cff) for the published 0.1.0.
  Check the release, commit, version, date and citation export.
  [Cite inputs separately](docs/reference-checks.md#cite-a-reproducible-result).
  Repeat the [two public r5r examples](docs/reference-checks.md#reproduce-the-r5r-examples)
  with the command from the release ZIP. Repeat after any relevant
  change to the software or the input versions.

### Extend integrations and independent comparisons

- [x] Separate [matrix costs and journey coverage](README.md#how-viafold-compares)
  in the README and [Python project description](python/PYPI.md#check-the-evidence).
  Check [two public r5r samples](docs/reference-checks.md#reproduce-the-r5r-examples)
  against the `9e12058` preview, including 45-minute destination counts.
  [Replay the three OTP panels](docs/reference-checks.md#replay-the-preview-against-otp)
  with default and adjusted policies.
- [x] [Trace the directed walk](docs/reference-checks.md#trace-the-one-way-approach)
  from grid row 11 to the platform and back on the public sample. One
  escalator accounts for all 3,879 transit differences. The 1,505,529
  walk-only results stayed unchanged. Retain the source direction.
  Another entrance would require independent evidence. The [synthetic
  test](tests/streets/landings.rs) covers both orientations and the
  [one-second cutoff difference](docs/stations.md#keep-a-connected-entrance-or-exit).

- [ ] After the first release, [repeat the comparison](docs/migration.md#compare-routing-workloads)
  with redistributable OSM and GTFS inputs. Publish versions, checksums,
  request generators, scoring code and per-run results. Report spread
  across independent launches and [shared successes](docs/reference-checks.md#timing-only-requests-solved-by-both-planners)
  alongside all requests. Separate matched
  search windows from production settings. Include coverage, latency,
  CPU and peak memory. Seek independent replication before generalizing
  the findings beyond the [measured workloads](docs/reference-checks.md).
- [ ] Prototype a read-only Model Context Protocol (MCP) adapter over
  the [existing interface](docs/protocol.md). Start with `matrix` and
  `route` on a configured graph. Check results against direct calls,
  bound output, support cancellation and [protect locations](SECURITY.md).
  Extend to reach, accessibility, assignment and fleet analysis on demand.
- [ ] Evaluate a skill-only plugin for ChatGPT and Codex before bundling
  a server. Check the submission requirements and assess the
  [MCP Registry](https://modelcontextprotocol.io/registry/about)
  separately once the adapter is publicly installable. Keep the local
  HTTP service private. Request approval before submission.
- [ ] Test a GeoPandas or QGIS workflow with an external user. Share
  reproducible examples in technical articles and relevant community
  directories. Consider a research paper after independent replication.

## Evidence and next checks

| Area | Verified so far | Next decision |
| --- | --- | --- |
| Explain journey differences | Journeys found in both engines and median absolute gaps were [61/72 and 32 s on A](docs/reference-checks.md#journeys-with-opentripplanner), [64/72 and 69 s on B with full waits](docs/reference-checks.md#journeys-on-a-network-with-headways), and [86/96 and 0 s on C at known entrances](docs/reference-checks.md#compare-exact-entrances). | Test [escalator travel time](docs/accuracy.md#separate-the-projection-from-the-transfer) independently of [direction and connectivity](docs/measurements.md#retain-a-connected-one-way-approach). The [ride audit](docs/reference-checks.md#vehicle-evidence-across-three-networks) found no mismatches in 966 ride checks. It does not validate street access. |
| Preserve analysis accuracy | Sampled matrices matched on one scheduled and one multi-feed frequency network. | Compare accessibility totals, fares and cutoff boundaries on a third input. |
| Lower memory and CPU | [Shared walks](docs/measurements.md#reuse-walks-across-matrix-cells) and [transfer checks](docs/measurements.md#skip-impossible-transfers) reduced repeat work. [Street geometry](docs/measurements.md#compact-street-geometry) reduced load peaks by 8–37 MiB across three graphs. | Check [the remaining fixed-speed tail latency](docs/measurements.md#http-and-the-combined-change) and workspace peaks with sustained concurrent requests. |
| Discover service | [Stop and line search](docs/catalogue.md) matched three [independent inventories](docs/reference-checks.md#stop-and-line-inventories) after import exclusions. | Verify cross-page reads during snapshot replacement and add station hierarchy lookup. |
| Distribute the engine | The [platform checks](docs/installation.md#platform-scope) cover local wheels and standalone commands on Linux, macOS and Windows. | Check registry installs, signing and [binary notices](THIRD_PARTY.md#changes-and-distribution) against approved release artifacts. |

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
| Time and predictions | [Service clocks](tests/clock.rs), [dated delays and alerts](docs/realtime.md) | Each [independent graph](docs/graphs.md) has one agency time zone. [Cross-zone journeys](#expand-journey-planning), added trips and vehicle location queries remain open. |
| Street and transit modes | [Station access](docs/stations.md), [street profiles](tests/streets.rs) and [scenarios](docs/advanced.md#test-a-service-change) | Verify shared vehicles and parking transfers against independent data alongside the [journey planning work](#expand-journey-planning). |

## Keeping this page current

- [ ] Move completed investigations into the [engineering log](CHANGELOG.md)
  or their evidence guides. Keep the summary short, preserve links
  and verify that each open item still has a decision and a check.

Update the relevant task and evidence when a priority or limit changes.
Link the test or measured comparison and name the next decision.
Record the revision, input class and tradeoffs in the [engineering log](CHANGELOG.md)
and keep non-public evidence outside Git. A passing build alone does
not establish routing equivalence.
