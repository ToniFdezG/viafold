# Release notes

## Unreleased

Reading a graph uses fewer temporary allocations for
[list boundaries](docs/measurements.md#read-list-offsets-in-place).
Versions 7 and 8 remain readable. No rebuild or migration is needed
for this change.

The [station guide](docs/stations.md#keep-a-connected-entrance-or-exit)
shows why a linked stop may only permit entry or exit and how the
last walking second can change an accessibility count. The routing
rules and saved graph remain unchanged by this check.

Use the [support guide](SUPPORT.md) for a reproducible report and the
[citation guide](docs/reference-checks.md#cite-a-reproducible-result)
to identify the software and inputs for a study.

The [recovery guide](docs/releasing.md#withdraw-a-faulty-version)
explains how to restore a known good version. Check existing locks and
exact pins even after a release has been withdrawn on PyPI.

On Linux the [performance check](docs/performance.md#separate-the-executable-from-other-resident-pages)
can show which pages were resident after a separate CLI replay.
Only the job log and summary include the breakdown. Dashboard results
and archived measurements are unchanged.

Use the [routing schema](docs/protocol.md#validate-a-routing-request-or-response)
to validate individual matrix and journey requests, results and errors.
The Python client now checks each matrix row against the request on
the stream and over HTTP. Invalid order, clock, column count or final
row count raises `ViafoldError`. Discard all rows from that query.
The published 0.1.0 client can accept a shortened response when the
end count matches the rows received. The wire format is unchanged.

The [upgrade guide](docs/upgrading.md) defines patch and minor changes,
a deprecation period and a way to restore an earlier client, command
and graph. The [platform check](.github/workflows/platforms.yml) compares
each candidate with the verified 0.1.0 downloads. It covers both
client versions and both engines over the stream and HTTP. Development
builds use graph format 8 and still read format 7.

[Recovery codes](docs/installation.md#recover-from-a-failed-request)
identify a missing graph, ZIP input, unsupported graph version, other
unreadable graph, interrupted engine and malformed request. Python
exceptions expose `code` and `recovery`. A failing command can now
exit with status 10–15. Treat any nonzero exit as a failure. The
stream keeps running after rejecting a request. Malformed input
adds two fields to its error record. HTTP retains existing statuses
and bodies with optional diagnostic headers. No graph migration
is required. A complete row with unreachable destinations is valid.

Scheduled trips that overtake one another now compete at each stop
in unpriced matrices. [The same two buses](docs/accuracy.md#a-later-vehicle-arrives-first)
give 15 minutes to the intermediate stop and 25 to the terminus,
previously 35. This can change accessibility, reach and expanded
time breakdowns. No graph rebuild or API change is required. Keep
the original graph, inputs and 0.1.0 binary for exact replay of
earlier results. Fare searches and transfer rules are unchanged.

[Map the first trip in Jupyter](docs/installation.md#open-the-notebook)
with the existing Python 0.1.0 wheel. Compare two departures, check
the transfer at its exact limit and see which destinations are still
reachable. The [installation guide](docs/installation.md#from-pypi)
also covers existing virtual environments and Windows Command Prompt.

[Compare Viafold revisions](https://tonifdezg.github.io/viafold/) on
scheduled and frequency service. The dashboard checks every response,
separates CLI and HTTP latency, CPU and peak memory, and reports
graph size. The [measurement guide](docs/performance.md#measure-peak-memory)
explains why earlier Linux memory figures are hidden. The benchmarks
use synthetic inputs and leave routing behavior unchanged. The
[standalone measurement tools](docs/measurements.md) also use the
corrected peak on Linux and require GNU time.

[`viafold demo`](docs/installation.md#try-the-cli-without-any-files)
runs the two-bus example in memory. Use `viafold COMMAND --help` or
`-h` to see the syntax for an individual command. The original 0.1.0
CLI and Python downloads still use the two-step example. These new
commands are already available in [Docker](docs/docker.md).

The [README](README.md) links the CLI version directly to its GitHub
Release. Use the badges to find supported platforms, the offline demo,
Docker setup, the agent skill and comparisons with R5 and OpenTripPlanner.

On reused local HTTP connections, try
[`--tcp-nodelay on`](docs/http.md#send-small-responses-on-reused-connections)
when short responses stall. The default socket behavior is unchanged.
Check [latency and CPU together](docs/measurements/container-http.md).

The [Python guide](docs/first-journey.md#choose-a-python-method) and
[agent skill](skills/viafold/SKILL.md#choose-the-time-argument) show
when to use a departure window, a list of fixed times or a single
clock. Compare the median with the actual scheduled journey in seconds.

See the [roadmap](ROADMAP.md#current-priorities) for work in progress.

## Docker 0.1.0-r1

[Run the Linux image](docs/docker.md) on AMD64 or ARM64 with
`docker run --rm ghcr.io/tonifdezg/viafold:0.1.0-r1 demo`. The image includes
the complete CLI, demo inputs and [private Compose example](docs/docker.md#serve-on-a-private-compose-network).
Keep a graph in a volume and mount it read-only for queries.
[Choose independent graphs](docs/docker.md#select-one-of-two-graphs)
by ID through a gateway with mutual TLS.

This [container build](https://github.com/ToniFdezG/viafold/actions/runs/52956765669) uses [`825278d`](https://github.com/ToniFdezG/viafold/commit/825278dd4d6463476466ecdc983001991a3dd92b) and adds
`demo`, command help and optional `--tcp-nodelay` to the 0.1.0 CLI.
[Pin the index digest](docs/docker.md#pin-the-image) for reproducibility.
The original Python wheels and standalone ZIPs are unchanged.

## 0.1.0

**30 December 2026** · [Python on PyPI](https://pypi.org/project/viafold/0.1.0/) · [Standalone CLI](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0) · [Source](https://github.com/ToniFdezG/viafold/tree/v0.1.0)

Viafold computes travel-time matrices and individual journeys on
the same OpenStreetMap and GTFS graph. The Python wheel includes
the same native executable as the standalone ZIP. Both carry a
small example that runs offline without a checkout.

| Start here | What to check |
| --- | --- |
| [Python 3.11 or later](docs/installation.md#install-from-a-wheel) | The [first matrix](docs/python.md#try-a-matrix-offline) returns `[15, 35]` and `[None, None]` in minutes. |
| [Standalone command](docs/installation.md#install-the-standalone-command) | The [bundled trip](docs/installation.md#try-the-bundled-cli-example) arrives at 08:30:01, one second after the deadline. |
| [Concurrent queries](docs/python.md#share-one-graph-across-threads) | Use a shared local service and set [resource limits](docs/http.md#limit-connections). |
| [Supported systems](docs/installation.md#platform-scope) | Match Linux x86_64, macOS arm64 or Windows x86_64 to the filename and verify the checksum. |

**Compatibility.** The Python API and stream can change before 1.0.
New graphs use format 8. Format 7 stays readable and retains its
version on save. Rebuild for finer station lengths and lift levels.
Keep the old command and its graph together when upgrading. The Rust
crates remain available from the source tree.

**Known matrix limits.** A scheduled vehicle that leaves later and
arrives earlier can be missed by `matrix` on a shared pattern. Entries
with `exact_times=1` still use sampled offsets. Physical transfers
can include a change forbidden by GTFS or miss a minimum wait.
All three can affect `accessibility` counts. For a fixed departure,
use `journey_matrix` or check `journey_durations` in seconds.
See [the three examples](docs/accuracy.md#choose-between-sampled-and-scheduled-times).

**Routing comparisons.** [Compare the bundled r5r examples](docs/reference-checks.md#reproduce-the-r5r-examples)
with the standalone command. In the Porto Alegre sample, the
`9e12058` preview reaches fewer destinations within 45 minutes from
17 origins at 08:10. See [journey coverage and waiting assumptions](docs/reference-checks.md#replay-the-preview-against-otp)
before migrating an OpenTripPlanner workload.

**Distribution checks.** [Clean installs on all three platforms](https://github.com/ToniFdezG/viafold/actions/runs/52828624271)
verified identical native commands from the wheel and the ZIP.
[PyPI attestations](https://pypi.org/project/viafold/0.1.0/#files) cover all three wheels.
The [manifest](https://github.com/ToniFdezG/viafold/releases/download/v0.1.0/PROVENANCE.json)
lists the six hashes and the [build](https://github.com/ToniFdezG/viafold/actions/runs/52825307756).
The manifest itself is unsigned. Its reviewed SHA-256 is
`9c8c6c4f99f0840e5953e74f2b81cb934e672f99036f7c7b56116b74b640db4c`.
[Reproduce the checks](docs/releasing.md#test-the-public-downloads).

**Python installation.** A [distribution wheel](docs/installation.md#test-distribution-metadata)
links to the guides at its source revision and specifies its exact
version. Ordinary source builds retain the preview upload guard.
Use the candidate record and checksums to distinguish files with
the same name.

**Stop checks.** `viafold validate` and both library interfaces now
report [population coverage](docs/installation.md#check-one-feed-before-building).
The bundled [GPWv4.11 estimate](THIRD_PARTY.md#population-screening-for-gtfs-stops)
replaces the earlier grid. Sparse-area warnings may change. Missing
estimates no longer trigger one. This check is advisory and needs no
external files. Saved graphs and routing results are unaffected.

**Native notices.** The wheel and CLI archive include [registry and
runtime notices](THIRD_PARTY.md#binary-distribution-terms). The wheel
describes the combined distribution in its license metadata. Viafold's
own work retains its MIT license. The [candidate checks](docs/installation.md#verify-an-offline-installation)
compare notices, synthetic examples and Python sources with the
packaging commit. They also verify the dependency graph offline,
including the exact versions and edges. Preview uploads remain disabled.

**Getting started.** The [project overview](README.md) links to the
[offline Python example](docs/python.md#try-a-matrix-offline), supported
inputs and interface guides. The [Viafold skill](docs/agents.md)
includes the same matrix, an arrival deadline, a route closure,
isochrones and a local graph build. The [Python project page](python/PYPI.md)
covers a saved example script and [route filters for renamed feeds](docs/installation.md#your-first-network).

### Development history

The following changes describe the steps leading to 0.1.0, newest
first. Use the compatibility guidance above when moving from an
earlier build.

- Plain cycling matrices, surface grids and opportunity scores now
  use [vertex labels](ARCHITECTURE.md#walking-from-each-origin).
  Riding and pushing still follow the permissions, direction,
  traffic stress and slope of each edge.

- Walking rows in street matrices, surface grids and opportunity
  scores use [the same exact seconds](ARCHITECTURE.md#walking-from-each-origin)
  as transit access. Retained street hierarchies no longer need
  a fresh edge cost table. Saved graphs remain compatible.

**Destination batches.** Grid and point linkage check cancellation
while initializing the output. A failed reservation returns an
error before any street projections are computed.

**Simultaneous isochrones.** Requests using the same street layer,
grid and street mode can [share preparation](ARCHITECTURE.md#walking-to-thousands-of-cells).
Cancellation while waiting leaves other readers running. A
cancelled reader can no longer accept a cached grid.

**Walking from stops.** A transit surface with several origins can
reuse [stop-to-cell walks](ARCHITECTURE.md#walking-to-thousands-of-cells)
within that request. The additional payload is limited to 8 MiB
per request. Shorter horizons, partial blocks and rows that do
not fit still use the full search.

**Surface percentiles.** Labels that select the same sample share a
[minute grid](crates/kernel/src/isochrone/mod.rs) and contour trace.
All labels, cutoff orders and empty polygons remain visible. Street
surfaces only store one grid per origin.

**Matrix and surface memory.** Street and transit workers now fill
[disjoint output rows](crates/kernel/src/rows.rs) without joining
a second copy of the complete surface. While preparing the result,
the worker checks cancellation every 64 KiB. Graphs and public
result ordering are unchanged.

**Transit cancellation.** A cancelled [matrix or surface](docs/http.md#bound-output-and-query-time)
stops delivering destinations to the reducer within the current
row, including direct walks and the final cell. Clients should
still discard all rows from an interrupted request.

**Python error handling.** The [HTTP client](docs/python.md#share-one-graph-across-threads)
raises `WorkerUnavailableError` when the service cannot start a
worker for an admitted request. Existing `ViafoldError` handlers
catch the new exception. `BusyError` still covers admission limits.

**HTTP worker failures.** If the server cannot start a worker
for an admitted request, it now releases the permit and returns
[a specific 503 response](docs/http.md#handle-failures). A
refresh that cannot start leaves the current snapshot in place.
Health probes continue on the event loop.

**Worker availability.** If the operating system refuses an extra
[routing thread](ARCHITECTURE.md#parallel-jobs), the kernel finishes
the unstarted jobs on the calling thread. This can take longer.
The same limits and cancellation rules apply.

**Scheduled fares.** Matrix workers now share [departure bounds](ARCHITECTURE.md#arrival-and-departure-storage)
and read the original trip clocks from the graph. The selected
vehicle, boarding slack, dwell times and saved graph format
stay the same.

**Cancellation during fare preparation.** Rust matrices and
passenger searches can stop during validation, rule conversion
and price comparisons. Cancellation remains cooperative.
See [query timeouts](docs/http.md#bound-output-and-query-time).

**Starting fare policies.** The Rust [fare builder](docs/advanced.md#start-with-no-transfer-discounts)
keeps names containing `&` and accepts crowded name buckets.
Generating all initial discounts now has a 64 MiB limit on
row data. Use `setup_fare_structure_with_transfers` with
`InitialTransfers::None` to add just the rules you need, or
`InitialTransfers::AllPairs { max_bytes }` for a custom budget.

**Large fare policies.** [Discount preparation](docs/advanced.md#compare-time-and-fare)
can now store just the defined prices and row offsets for sparse
policies. Full tables keep a direct lookup. Both preserve zero
prices, direction and the last rule for a repeated pair.
Fixed decimal prices now skip temporary text while preserving
the same rounding to cents.

**Fare rules across feeds.** The Rust [fare builder](docs/advanced.md#set-fares-across-feeds)
sets `FarePerRoute::feed_id` when agency and route IDs repeat across
feeds. Previously the generated rows failed validation. Older
policies still share prices across feeds. A policy with scoped rows
needs a reader that understands the new column. No saved graph
migration is required.

**Ride limits in fare matrices.** The [fare search](docs/advanced.md#compare-time-and-fare)
now honors the largest accepted ride count. That value could
overflow in checked builds or end a search after one ride.
Workers can skip unused transfers after the last boarding
without changing the final walk to the destination.

**Cancellation in fare matrices.** The
[fare router](crates/kernel/src/transit/mcraptor.rs) can stop
during a round and checks the token after handing off the last
draw. See [query timeouts](docs/http.md#bound-output-and-query-time).
Workers reuse boarding buffers and [fare lists](crates/kernel/src/transit/mcraptor/bags.rs)
for reached stops. The order of ties stays the same.

**Frequency service in fare matrices.** The
[frequency search](crates/kernel/src/transit/mcraptor/frequency.rs)
can skip a boarding when every possible alighting is too late,
too expensive or covered by an earlier rider. The same seeds,
transfer rules and boarding order apply.

**Fare matrices.** Preparing [scheduled trips](crates/kernel/src/transit/mcraptor/timetable.rs)
now scans stop positions twice to find repeated stops, even on long
loops. Cancelled requests can stop while reading the clock columns.
Boarding order, fare rules and the saved graph format are unchanged.

**Cancellation before boarding.** [Transit matrices](docs/http.md#bound-output-and-query-time)
can stop while selecting active trips and frequency periods.
Journey and fleet calculations can stop while matching through
services. Existing graph files and response formats still work.

**Cancellation during matrix access.** An interrupted transit
matrix can stop while walking from a single origin. Workers skip
incomplete access rows and check for cancellation while collecting
stops and direct walking times. See [query timeouts](docs/http.md#bound-output-and-query-time).

**Walking access in transit matrices.** Workers reuse smaller
[blocks of exact seconds](ARCHITECTURE.md#walking-from-each-origin)
and keep pending street edges in time order. Longer limits and large
initial costs use full-width storage. Walking limits, outputs and the
saved graph format are unchanged.

**Native comparisons.** The [comparison driver](docs/measurements.md#compare-native-routers)
accepts walking and trip limits in minutes and walking speed in km/h.
Existing workloads keep their previous values.

**HTTP workload comparisons.** Use [`--work-unit` and `--max-work`](docs/measurements.md#limit-the-work-in-flight-at-the-caller)
in the fixed-rate driver to cap outstanding calls, endpoints or
pairs. Reports distinguish skipped calls from server refusals and
track consecutive missed deadlines.

**Queue recovery.** As soon as a queued caller gets a worker, a new
request can take the vacant waiting place. This prevents a false
`503` before the newly admitted caller resumes.
[Uploads awaiting admission](docs/http.md#absorb-a-short-burst)
release their waiting places when the server observes a disconnect.
Keep both sides of the socket open for a response. Queued callers
using `Expect: 100-continue` should wait before sending a body.

**Per-graph admission.** Add [`admission` to a graph](docs/graphs.md#limit-requests-per-graph)
to cap its workers and waiting requests. The oldest eligible waiter
gets the next worker. One queue timeout and the existing `503` busy
response cover both limits.
Omit the field to keep sharing all slots.

**Python project page.** The [preview description](python/PYPI.md)
walks through installation, two departures, a missed connection,
a route closure and a local build. Compare the examples with the
[illustrated tutorial](docs/first-journey.md). The example has no
additional runtime dependencies.

**Offline Python example.** [Run the first matrix](docs/python.md#try-a-matrix-offline)
with `viafold.example_network()`. The wheel includes a synthetic street
grid, timetable and notices. One temporary graph serves both departure
times and the detailed route. Closing the context removes its files.

**Python graph selection.** Use [`serve_graphs` or `HttpGraphs`](docs/python.md#select-independent-graphs)
for several graph IDs in one connection pool. Pass `graph_id` to
`HttpNetwork` for a dedicated client. Probe `ready()` without loading
the graph. Unknown IDs and insufficient graph memory have distinct
errors. Existing fixed-graph clients keep their arguments. The
shared server options are now typed by `ServerOptions`.

**Independent networks on one server.** Run
[`viafold serve --graphs`](docs/graphs.md) with a local manifest.
Select a graph by ID for each request. The service loads on demand,
shares worker and memory reservations, can replace resident files and
evicts idle graphs first. Other callers can use spare capacity while
an eviction completes. Keep omitting the selector on fixed graph servers.
Each connected network still uses a single agency clock.

**Saved graphs.** [Open a graph with a byte limit](docs/installation.md#pin-an-open-graph)
and keep the same file descriptor through validation. The new
`GraphFile` API supports both existing file formats.

**Shared CPU budgets.** Assign the same [`RoutingBudget`](docs/installation.md#share-capacity-across-networks)
to independent Rust engines and their realtime views. Continue to
bound simultaneous application callers separately.

**Local Rust packages.** [Verify both preview source archives](docs/installation.md#verify-the-rust-packages)
outside the checkout. The main crate requires its matching kernel
version. Publishing remains disabled.

**HTTP timeouts.** If the event loop resumes at or after a deadline,
a [queued call](docs/http.md#absorb-a-short-burst) now returns 503
and a late [upload](docs/http.md#handle-failures) returns 408, even
when a worker or the final bytes are available at that moment.
A [stalled write](docs/http.md#limit-connections) closes without
sending more bytes after its deadline.

**Standalone command.** Build a [platform ZIP](docs/installation.md#build-a-command-archive)
and a SHA-256 checksum from a local wheel. Keep the executable,
notices and dependency inventory together. A [consumer check](scripts/check_cli.py)
can switch between compatible builds on a single saved graph.
Building the ZIP leaves both public channels unchanged.

**HTTP uploads from Python.** A reset while sending a request can
leave a complete busy response on the same connection. The client
now checks that reply and reports a confirmed refusal to the caller.
It never resends the request. Set [`wait_for_admission=True`](docs/python.md#wait-before-uploading-a-large-request)
on `HttpNetwork` or `serve` to withhold the body until the server
has reserved a worker. Sending immediately remains the default.

**HTTP capacity.** With a [queue timeout](docs/http.md#absorb-a-short-burst)
set, choose the total number of waiting requests with `--max-queued`
or [`max_queued` in Python](docs/python.md#share-one-graph-across-threads).
This leaves the worker and routing thread limits unchanged. Waiting
remains off by default. An enabled queue still has one place per
worker unless you set the new option.

**Local packages.** [Check a wheel offline](docs/installation.md#verify-an-offline-installation)
in a fresh application or use a compatible earlier wheel to rehearse
replacement and rollback. The Python package and CLI still ship
together. The check never publishes a package.

**HTTP shutdown.** On a [stop signal](docs/http.md#stop-a-server)
the standalone server stops accepting connections and gives current
requests up to 30 seconds in total to finish. Use `--shutdown-timeout-s`
to change this deadline. The Python service owner accepts
`shutdown_timeout_s` and still limits the wait on context exit.

**HTTP readiness.** The new [`GET /readyz` probe](docs/http.md#check-readiness)
checks the active graph without waiting for a worker. It returns 503
during publication or when the snapshot age policy fails. Continue
using `GET /healthz` for liveness.

**HTTP measurements.** Pass `--by-operation` to [the HTTP drivers](docs/measurements.md#compare-operations-within-a-workload)
to compare latency, completed requests and retries by operation and
journey direction. A regression budget also checks each group's
p50 and p95. Omit the option for the original overall report.

**Matrix timetables.** Searches without fares now read scheduled
vehicle times directly from the graph. Readers on the same calendar
share a [bounded departure index](ARCHITECTURE.md#arrival-and-departure-storage)
for vehicles that can overtake. Each query keeps its own trip selection,
boarding state and headway draws. Fare queries retain their table of
departures by stop. Existing saved graphs and requests are unchanged.

**Matrix memory.** Workers now allocate walking costs in blocks as
they reach streets during access and egress. This reduces temporary
memory for local walks on large graphs. A walk that covers the whole
graph can use slightly more memory for the block index. Existing graph
files, time limits and result ordering are unchanged.

**HTTP connection limits.** The [loopback server](docs/http.md#limit-connections)
now accepts up to 128 sockets by default. A request header including
idle time, or a stalled socket write, has 120 seconds. Set
`--max-connections` and `--connection-timeout-s` to change those
limits. Python's [`serve`](docs/python.md#capacity-and-failures)
accepts both settings. A timeout can end the connection without a
status or terminal record. Use a separate query deadline for routing.

**Concurrent Python queries.** [Share one local graph](docs/python.md#share-one-graph-across-threads)
with `viafold.serve` or connect to a running service with
`viafold.HttpNetwork`. Both expose read-only typed queries. Each reader
has its own connection and can close a partial iterator independently.
`BusyError.source` identifies where admission failed. No automatic
retries. Keep the existing `Network` for exports and manual refresh.

**Python response checks.** Passenger assignment readers now require
exactly one summary as the last data row before the final count. A
missing or misplaced summary raises `ViafoldError`. Discard partial
results if a read fails.

**Concurrent requests to the same destination.** When a destination
walk is reused, matching searches can [share the preparation of its
bounds](ARCHITECTURE.md#where-resources-go). Waiting queries can
cancel independently. Unrelated destinations can proceed in parallel.

**Repeated destinations.** Searches without a walking objective
can retain [destination bounds](crates/kernel/src/options/bounds/destinations.rs)
in six bytes per stop when the values fit exactly. Readers share
both compact and full entries across queries. The existing cache
limits and saved graph format are unchanged.

**Simultaneous journeys.** Calls with matching service and walking
policies can [share a cold service index](docs/http.md#bound-output-and-query-time).
A waiting request can cancel independently. An interrupted builder
leaves the previous index available. Search criteria, output and
saved graphs are unchanged.

**Overnight queries.** [Adjacent dates](docs/protocol.md#overnight-trips)
can reuse the current timetable while a replacement is prepared. A
request can cancel independently while waiting or projecting trips.
Rust callers can use `kernel::calendar_window_with_cancel`. The existing
entry point and saved graph format are unchanged.

**Short bursts.** [Set an HTTP queue timeout](docs/http.md#absorb-a-short-burst)
to let up to one more request per worker wait before admission. The
default still rejects excess requests immediately. Query deadlines
and the routing thread budget remain independent.

**HTTP concurrency.** [Set a shared routing limit](docs/http.md#capacity-and-privacy)
with `viafold serve --routing-threads`. By default all workers share
the available parallelism with one thread guaranteed to each. Decode
bodies off the event loop. A full output queue now respects the
remaining query time. Discard responses missing the final record.

**Embedded concurrency.** [Share spare routing threads](docs/installation.md#share-routing-threads)
between Rust calls and realtime views with `Engine::with_routing_threads`.
Each parallel query leaves a share for later callers. Calling threads
participate in parallel work. The embedding application
still controls how many queries may enter at once.

**Breaking Rust change.** Use [`kernel::trip_options` for paired
journeys](docs/advanced.md#choose-the-rust-itinerary-search).
The kernel no longer exports `detailed_itineraries`,
`detailed_itineraries_noted`, `ItineraryParams` or `ItineraryNotes`.
Choose the departure sample and grouping explicitly when migrating.
[Check tied alternatives](docs/accuracy.md#migrate-paired-itinerary-callers)
if the order of paths or the mix of walking and waiting matters.
Transfer minima and prohibitions retain the incoming vehicle identity.
The public engine, stream, HTTP and Python interfaces and saved graph
format are unchanged. Sampled matrices retain their existing rules.

**Timetable validation.** Passenger searches and sampled matrices
reject an active, selected trip with missing stop clocks during
preparation. This includes frequency templates and fare queries.
Earlier builds could silently skip a trip or accept an incomplete
template. No graph format change is required.

**Scheduled route margins.** `OptionGrouping::RoutesWithin` keeps
[distinct route sequences](docs/advanced.md#retain-nearby-scheduled-departures)
within a caller-supplied time margin and label budget. An exhausted
budget fails the request.

**Route alternatives.** Rust callers can [group trips by route](docs/advanced.md#group-trips-by-route)
and compare direct street travel independently of transit. The default
grouping still distinguishes boarding and alighting stops. Inspect
published transfer constraints on the transit layer.

**Rust departure samples.** `kernel::trip_options` accepts
[origin-seeded departure clocks](docs/advanced.md#choose-departure-samples).
The minute grid remains the default. Estimated headways and sampled
matrix rules are unchanged.

**Reusable imports.** The CLI flag `build --reuse`,
[Python's `build_cached`](docs/python.md#reuse-the-import-between-runs)
and the Rust API
[`Engine::build_cached`](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
can maintain one saved graph per path. Changes in sources, feed order or
options trigger a new import. Existing ordinary graphs are preserved.
The saved format stays at version 8.

**Frequency assignment.** Use `assign_frequency` from Rust, Python,
the CLI or HTTP to [split riders across suitable lines](docs/frequency-assignment.md).
Service counts and waits give estimated loads and travel times without
a specific vehicle clock. Scheduled continuations keep one boarding.
The existing `assign` operation retains its timetable behavior.

**Pedestrian direction correction.** Rebuild to honor [escalator and
moving walkway directions](docs/stations.md#check-the-direction-of-a-moving-stairway)
and explicit `foot:forward` and `foot:backward` denials. Earlier imports
could offer a walk against the indicated direction. A route or matrix
cell can now take a detour or be unreachable. No file migration is
required. Previously saved graphs retain their old permissions.

Walking projections can now reach a [one-way landing](docs/stations.md#enter-and-leave-a-one-way-footway)
even without an adjacent two-way edge. Point queries use the new
projection with existing graphs. Rebuild to update permanent links
to stops. Inspect the reported gaps when a point moves to another path.

Rebuild to [keep connected station approaches](docs/stations.md#keep-a-connected-entrance-or-exit)
with no walking route back. The pedestrian island filter still drops
components below 40 vertices. A previously filtered branch can change
nearby projections and reachable stops.

With `walk_intersections`, [an exact end vertex](docs/stations.md#walk-from-the-exact-end-of-a-street)
costs zero from that end and the full street length from the other.
This can change a boarding or deadline near a rounding boundary.
It applies to existing graphs without a rebuild.

Build with [pedestrian boundaries](docs/installation.md#walk-around-an-outdoor-pedestrian-area)
to walk along eligible outer ways of OSM pedestrian multipolygons.
Use `--pedestrian-boundaries`, Python `pedestrian_boundaries=True` or
Rust `Engine::build_with_options`. The option adds a read pass at build
time and can change street projections and reachable journeys. It is
off by default. Existing graphs remain readable. Rebuild to opt in.

Detailed searches can count the minimum remaining boardings with
a [queue of stops](docs/measurements.md#count-boardings-by-stop).
Through vehicles keep their zero boarding cost across closed terminals.
Journey clocks, estimates and the saved format are unchanged.

Changing walking speed can now reuse previously computed station
transfers. Up to four previous clocks share 512 KiB of extra payload
per graph. [Retention and eviction](ARCHITECTURE.md#station-transfer-rows)
leave the input, saved graph and walking rules unchanged.

Changing walking speed, station timing or transfer distance can reuse
the active vehicles in a detailed search. Walking costs and destination
bounds are recomputed for the new request. The reverse search can
[share incoming distances](docs/measurements.md#share-distance-arrays)
when a change of speed or distance limit admits the same walks. A
clock with private station costs keeps its own distances.

Street geometry with little coordinate reuse needs less temporary
memory during loading. Existing files use the same format, coordinate
precision and point order. No rebuild is needed.

The [native matrix comparison](docs/measurements.md#compare-native-routers)
can exercise time windows, repeated percentiles and a per-boarding
fare limit. Existing workloads keep their previous defaults.

[Fare matrices](docs/advanced.md#compare-time-and-fare) now prepare
only the timetable they read. Workers share the draw order and
sample independently. Public inputs, graph files and seeded results
are unchanged.

The [HTTP comparison](docs/measurements.md#detect-performance-regressions)
now alternates binaries within each client count. New reports include
an `order` field. Rerun older comparisons that mixed client counts
before using them for performance budgets.

At a different walking speed, [station transfers](docs/measurements.md#price-each-transfer-once)
can finish as soon as every possible stop has a price. A larger
cache entry can reduce the number of retained bounds. The distance
limit, order of tied stops and saved graphs are unchanged.

Deadline searches can [skip stops that need too many boardings](docs/measurements.md#count-remaining-boardings).
The reverse table now uses nine bytes per stop. Fewer windows may
fit in a worker's cache. The full search remains available.

On services with many departures, detailed journeys can skip
[boardings that cannot reach the destination in time](docs/measurements.md#limit-the-last-useful-boarding).
The frequency index uses half the previous space for period bounds.
Boarding, waiting and arrival times still use exact seconds.

Repeated journeys can now [reuse a verified transfer walk](docs/measurements.md#reuse-directed-transfers)
in the same direction. The current service and transfer rules still
determine whether the passenger can board. No graph rebuild is needed.

Repeated journeys now store a constant-size [street extent](docs/measurements.md#replay-a-walking-extent)
alongside exact walking paths to platforms. A possible direct walk
still runs the street search with the current time limit.

[Pedestrian access](docs/measurements.md#time-limited-pedestrian-access)
with intersection delays or fractional station times now shares
work at each visited junction. No graph rebuild or policy change
is required.

[`journey_window`](docs/protocol.md#sample-a-journey-window) returns
distinct itineraries across sampled departures or deadlines in Rust,
Python, the CLI and HTTP. Each clock has an explicit status. Limits
apply to the number of samples and reconstructed trips. Existing
graphs are compatible.

Use [`prefer_less_walking`](docs/protocol.md#prefer-less-walking) to
choose less walking when the arrival and boarding count tie. It is
off by default. Rust callers constructing `RoutePolicy` or
`TimingPolicy` with all fields should add `prefer_less_walking: false`
or use their defaults. No graph migration is needed.

[Deadline journeys](docs/measurements.md#compare-scheduled-scans-for-a-deadline)
skip scheduled vehicles that cannot reach a usable exit in time.
Journey selection, transfer rules and the graph format are unchanged.

[`journey_matrix`](docs/protocol.md#journey-matrix) and `journey_durations`
reuse identical inputs within each batch. Duplicate rows and columns,
their order, all validation limits and per-cell status are preserved.

[`journey_durations`](docs/protocol.md#duration-only) returns travel times
in seconds under the same policy as `journey_matrix`. Use it in Rust,
the CLI, HTTP or Python. The compact stream separates unreachable
destinations, trips requiring estimates and estimated durations.
[Parquet and CSV](docs/export.md#journey-times) keep one status per
cell. Rust callers matching all `TableRequest` variants should handle
`JourneyDurations`. Existing queries and graphs remain valid.

[Direct walks and bicycle rides](ARCHITECTURE.md#direct-walks-and-bicycle-rides)
can use a faster station passage even if reaching it initially takes
the traveller away from the destination. Transfer walks keep a slower
approach when it saves enough distance for the last street. The
reported shape or distance can change on an equal-time route.
Existing graphs and requests remain compatible.

Viafold stores [street geometry and way IDs](ARCHITECTURE.md#street-geometry-in-memory)
more compactly in memory. All coordinate bits, signed IDs and point
order are preserved. Existing format 7 and 8 graphs need no rebuild.
Use [a single inventory request](docs/measurements.md#compact-street-geometry)
with `scripts/measure.py --repeats 0` to check the load cost.

Detailed searches can [skip a station transfer walk](ARCHITECTURE.md#station-transfer-rows)
when even the earliest possible arrival at every platform would be
rejected. Alternate walking speeds share one compact stop directory.
The routing policy, saved graph and request format are unchanged.

Transit journeys and `stop_access` can start or end [at an exact
GTFS entrance](docs/stations.md#start-at-a-known-entrance). Set
`policy.exact_entrances` on journey requests or `exact_entrances` on
stop access. The optional `at_entrance` flag identifies a selected
station walk without a street connector. Existing requests and saved
graphs remain valid. Rust callers constructing full policy or request
literals should set the new field to `false` for the previous behavior.

Git commit IDs changed when the public history was rebuilt around
the selected source components. Follow the [checkout guide](CONTRIBUTING.md#working-from-an-older-checkout)
before contributing from an older clone. The license, saved graphs
and API are unchanged by this maintenance.

Viafold's original code and documentation are now under the
[MIT License](LICENSE). The [third-party terms](THIRD_PARTY.md)
remain in effect. The [repository](https://github.com/ToniFdezG/viafold)
is public. Use the [private reporting channel](SECURITY.md)
for security issues.

[Detailed searches](ARCHITECTURE.md#station-transfer-rows) can reuse
station transfer bounds when passengers change walking speeds or
timing policies. The shared cache retains up to 2 MiB of slots and
rows per graph. Exact walking charges and the file format are unchanged.

[Detailed deadline queries](docs/accuracy.md#verify-the-last-departure)
reuse the last forward search when it already holds the chosen
itinerary. No request fields, time limits or result formats change.

The [last departure search](docs/accuracy.md#check-a-continuation-in-reverse)
now follows explicit stay-seated links across trip IDs, branches and
midnight without charging a new boarding or a transfer margin.

Arrival deadlines can now use a [reverse scan on frequency service](docs/accuracy.md#invert-a-frequency-period).
The forward search still verifies the selected second. Both wait
policies retain their previous interval endpoints and rounding.

Choose a [station timing model](docs/stations.md#choose-how-station-walks-are-timed)
for indoor paths, stop access and detailed journeys. `per_step` retains
the existing behavior. `walk_speed` accumulates milliseconds and charges
stairs in either direction. `otp` is for comparisons and can give
a descent zero elapsed time. The two optional models add `duration_ms`
to each station step. Rust callers constructing full request or timing
literals should supply `pathway_timing` or use the default.

**New graphs use format 8.** Version 7 files still load and remain
version 7 on save. Rebuild to retain submillimetre lengths and lift
levels. Keep a version 7 copy for older readers.

Detailed requests accept [`transfer_slack_mode`](docs/protocol.md#calendars-and-transfer-rules).
Choose `after_minimum` to keep a passenger margin beyond the published
transfer interval. The default `after_walk` preserves existing results.
Rust callers constructing full `RoutePolicy` or `kernel::TimingPolicy`
literals need the new field or a default update.

[Audit route and plan replies](docs/accuracy.md#audit-the-vehicles-in-a-reply)
against static GTFS archives. The checker reports counts and
distinguishes scheduled clocks, estimates and timing mismatches.

The [execution trace](ARCHITECTURE.md) follows a sampled matrix,
a journey matrix and a route from the shared graph to their results.
The [street index](ARCHITECTURE.md#street-directions) shows how the
reverse iterator reads a single adjacency table. Follow
[station choices](docs/stations.md) and compare
[vehicle assignments with peak service](docs/service.md#follow-six-departures).
All figures have narrow layouts and a dark palette in viewers that
support embedded color preferences.

[Arrival matrices](docs/accuracy.md#verify-the-last-departure) can
skip connections that miss every remaining departure or exit.
The deadline and the last usable boarding second remain inclusive.

[Journey matrices](docs/protocol.md#journey-matrix) share walking
times across workers and can reuse the last layout when service
times change. A network may retain projected locations until
replacement or shutdown. See [security](SECURITY.md).

[Arrival matrices](docs/measurements.md#share-deadline-predictions)
reuse reverse timetable work across origins. A forward search still
verifies the latest departure for each pair.

Detailed searches can [skip inactive service periods](docs/measurements.md#skip-inactive-headway-periods)
on lines with many headway templates. Boarding rules and the saved
graph format stay the same.

[Frequency waits](docs/computations.md#estimate-a-wait-between-vehicles)
can now reserve a whole headway per boarding on services without a
fixed timetable. Opt in with `policy.frequency_wait` set to
`full_headway` and `allow_estimates` enabled. The default keeps the
previous clocks. Estimated rides report the rule under
`quality.frequency_wait`. Existing saved graphs need no rebuild.

Rust callers constructing all fields of `RoutePolicy`, `kernel::TimingPolicy`
or `model::TransitQuality` must supply `frequency_wait`, `full_headway`
or `frequency_wait` respectively. Use `..Default::default()` on policy
literals to retain the previous behavior. Older serialized journeys
still load.

[Browse stops and lines](docs/catalogue.md) from Rust, Python, the CLI
or HTTP. Limit results by service date, search near a point and follow
`next` for later pages. The graph inventory now includes
`dropped_trips` by feed and reason. Rust callers constructing `Inventory`
as a struct literal must include this new field.

Graph loading now rejects inconsistent feed import reports, even with
a valid checksum. Valid format 7 graphs require no rebuild.

[Station transfers](ARCHITECTURE.md#station-transfer-rows) at a
different walking speed now load as a search reaches each stop.
The first query that actually uses a transfer can pay its calculation
cost. The base graph and walking rules stay unchanged.

[Trip labels](ARCHITECTURE.md#trip-labels) can share memory across
vehicles. Existing graphs, identifiers, destination signs and fleet
reports keep their format.

[Timetable storage](ARCHITECTURE.md#arrival-and-departure-storage)
shares identical departure and arrival columns. Existing graphs load
without a rebuild. A new prediction can still change either event
independently.

[Vehicle occupancy](docs/assignment.md#check-vehicle-occupancy) is
optional on `assign` in Rust, Python, the CLI and HTTP. Supply capacity
rules to see crowding by departure, line and network. Passenger routes
remain unchanged. Existing wire requests need no changes. Rust callers
constructing `AssignmentRequest` literals must add `capacity: None` to
keep their previous behavior.

[Detailed search](docs/measurements.md#compare-search-workspace) uses
less per-worker memory for live stops and candidates. Existing graph
files and all response formats are unchanged.

[Journey matrices and passenger assignments](docs/measurements.md#compare-shared-departures)
can share work across destinations for a fixed departure. Input order,
selected rides and strict estimate reporting stay the same.

[Identical endpoints](docs/protocol.md#check-projections) now produce
a stationary detailed journey after the usual eligibility checks.
There is no round trip to the projected street. A sampled travel-time
matrix continues to use its own distance calculation.

[Passenger assignment](docs/assignment.md) is available through Rust,
Python, the CLI and HTTP. Use `assign` with sparse weighted demand to
measure loads by line and departure, transfer volumes, passenger-km and
hours on board. This model assumes unconstrained capacity.

Rust callers can [trace sparse journeys](docs/advanced.md#trace-sparse-journeys)
with one departure or arrival deadline per pair. The result includes
selected rides, stop positions and stay-seated changes without geometry.

Reading pattern distances and the first service report for a graph
uses a [temporary shape index](ARCHITECTURE.md#shape-distances).
The graph format and travel policies are unchanged.

[`supply` and `fleet`](docs/protocol.md#service-and-fleet) now stream
service and fleet reports in Python, the CLI and HTTP. Individual runs
are opt-in. Consumers must read the final row count.

The [service planning guide](docs/service.md) covers the new Rust
`transit_supply` and `transit_vehicles` calls. Count service by band,
follow vehicles across lines and compare turnaround policies. Graphs
keep their existing format.

Use [facilities and catchments](docs/protocol.md#facilities-and-catchments)
with a sampled matrix or detailed travel times through Rust, Python,
the stream or HTTP. The [planning guide](docs/facilities.md) includes
a worked example and explains which solutions have a proof.

The Rust kernel accepts borrowed matrix rows for facility planning,
supply-to-demand ratios, straight-line distance pairs and budget allocation.

The [development checks](CONTRIBUTING.md) use the same Rust engine as
the package. Compare releases with the [route driver](docs/measurements.md#compare-native-journeys).
New scenario lines without a calendar use the synthetic service ID
`viafold:every_day`. Data imported from GTFS keeps its original IDs.

- [Journey matrices](docs/measurements.md#when-a-matrix-can-skip-a-walk)
  can skip direct walks that are outside a previously searched area.
  Time limits, missing results and returned clocks keep their meanings.

- [Arrival deadlines](docs/accuracy.md#verify-the-last-departure)
  can use a reverse scan to locate the last departure. The full
  search still checks the exact boarding and transfer rules.

- [Detailed routing](ARCHITECTURE.md#where-resources-go) can reuse
  exact lower bounds when a destination walk recurs on the same
  service index. The index may retain up to 2 MiB of additional data.

- [Plans and stop inspection](ARCHITECTURE.md#where-resources-go)
  can reuse projections and footpaths when the service clock changes.
  The network keeps up to 2 MiB of path data in memory. See the
  [privacy guidance](SECURITY.md#operating-boundary).

- Walking to or from transit stops can reuse the first valid expansion
  of each street edge. Searches with [intersection costs](docs/protocol.md#detailed-route)
  continue to distinguish incoming directions.

- [Journey planning](ARCHITECTURE.md#where-resources-go) skips a
  direct walk search when the access walk already rules it out.

- [First journey](docs/first-journey.md) walks through a graph,
  connection and service closure. The [migration guide](docs/migration.md)
  maps common analysis and journey planning tasks to the Viafold API.

- Loading and validating GTFS archives now reads CSV tables in
  [bounded blocks](ARCHITECTURE.md#timetable-rows). Invalid ZIP64 size
  claims fail without overflowing the compression ratio check.

- A checked graph build decodes the two largest GTFS tables once.
  [Import behavior](ARCHITECTURE.md#timetable-rows) and graph
  compatibility are unchanged.

- [Timetable compilation](ARCHITECTURE.md#timetable-rows) uses less
  memory for large schedules and shape files. Each repeated sequence
  still keeps the last record in the file.

- [Graph construction](ARCHITECTURE.md#street-compilation) now
  reuses memory while importing OpenStreetMap ways. Street permissions,
  timing policy and saved graph format are unchanged.

- [Sampled transit](docs/protocol.md#matrix) and accessibility
  scan fewer stops and periods on frequency routes. The arrival
  calculations and seeded samples retain their original units and order.

- [Transit matrices](docs/protocol.md#matrix) and accessibility reuse
  street times and destination links within a request. Rust callers can
  use [TransitBatch](docs/advanced.md#reuse-a-transit-query-across-departure-times)
  to choose the next departure and origin range.

- [Transit matrices and accessibility](ARCHITECTURE.md#where-resources-go)
  use one output buffer per chunk, reducing peak memory on wide rows.

- [Convert a clock](docs/protocol.md#convert-a-service-clock) with
  `Engine::clock`, Python's `network.clock` or the `clock` operation
  over HTTP and the CLI. Local times in a repeated hour require an
  explicit offset. Converted values keep whole seconds and input order.

- [Detailed journeys and platform walks](docs/stations.md#allow-more-time-for-stairs)
  accept `stairs_time_factor` from 1 to 10. The default is 1. Older
  graphs continue to work at this setting. Rebuild if `info` reports
  `osm_stairs: false` and you need a multiplier. Sampled matrices retain
  their existing timing rules.

- [Endpoint projection](ARCHITECTURE.md#street-projections) checks
  fewer street segments in dense areas. Search radii, distance
  arithmetic and tie breaking are unchanged.

- [Graph loading](ARCHITECTURE.md#where-resources-go) uses less temporary
  memory for large street and shape tables and rejects an incomplete
  section header. Existing format 7 graphs remain compatible.

- Cancelling a request now interrupts station transfer preparation
  between stops. [Concurrent callers](docs/http.md) can continue using
  the cached walking speed during a new calculation.

- Searches at a different walking speed reuse the recorded extent of
  [station paths](docs/stations.md). This reduces transfer setup work
  without changing the saved graph or the walking limits.

- Set [`limits.route_filter`](docs/protocol.md#select-transit-routes) to
  include or exclude lines on one request. The graph and timetables
  stay unchanged. Rust callers using exhaustive struct literals should
  add `route_filter: None` to `Limits` and `routes: None` to the kernel
  parameter types, or use their defaults.

- Query [departures and arrivals](docs/protocol.md#check-departures-and-arrivals)
  with `stop_board`. Predictions, non-exact intervals and inferred times
  require `allow_estimates`. Use `adjacent_days` for nearby service dates.

- Frequency periods start at the first departure. If a vehicle waits
  at its first stop, [timetable offsets](docs/protocol.md#inspect-a-graph-or-a-trip)
  now begin with a negative arrival and a zero departure. Format-7
  graphs load without rebuilding. Recompute affected query outputs.

- Timed [street projections](docs/protocol.md#check-projections) include
  `connector_ms` so clients can inspect the walking cost at each end
  even if street geometry is missing.

- Use [stop access](docs/protocol.md#walk-to-or-from-stops) to check which
  platforms are within walking time of a point in either direction.
  Results distinguish an unlinked point, a rejected street projection
  and a valid projection with no stops in range.

- Detailed routes and [journey matrices](docs/protocol.md#journey-matrix)
  now accept the last allowed walking second and consider all stops
  in range. Previously a trip could disappear in a dense area or
  exactly at a walking or transfer limit.

- Set [`--query-timeout-s`](docs/http.md#capacity-and-privacy) to
  limit HTTP search time. Closing the response also cancels pending
  work. Rust callers can share a `CancelToken` with a query.

- Use [journey matrices](docs/protocol.md#journey-matrix) to find the
  latest departure for each deadline or the earliest arrival for each
  departure. The new interface shares the detailed route policy and
  preserves estimates and missing service in [exports](docs/export.md#journey-times).

**Rebuild networks for file format 7.** Journeys and analyses support
[staying on board](docs/protocol.md#staying-on-board) across scheduled
GTFS trips. Count boardings from the journey summary. A transit leg
with `staySeated` continues the previous boarding. Its
`onboardDwellSeconds` contribute to riding time. `info` distinguishes
through pairs from mandatory reboarding and unsupported frequency links.

**Format 6 added station profiles.** The [station guide](docs/stations.md)
shows how to inspect a one-way entrance and plan a step-free trip.

- Use `--profile step_free` or `--profile wheelchair` in the CLI, or
  `viafold.build(..., profile="wheelchair")` in Python. The profile
  applies to the entire graph, including time matrices.
- Use `station_path` for signs, stair counts, width, gradient and
  walking times. Journey legs include the actual `stationSteps`.
  The time source distinguishes operator clocks from modeled costs.
- The GTFS preflight checks station paths. Missing optional indoor
  coordinates no longer produce population warnings.

- Fare searches honor closed stops. Fare tables accept routes with one
  display name and reject duplicate agency and route pairs.

- Set [`limits.adjacent_days`](docs/protocol.md#overnight-trips) to
  route and analyze across service dates. Each ride carries its own
  `serviceDate` and an offset when needed. The default still evaluates
  one service date.

- Add [GTFS Realtime snapshots](docs/realtime.md) to Rust, Python,
  stream, file exports and local HTTP. Use dated delays, skipped stops,
  cancellations and multilingual alerts. Each refresh validates all
  sources before activation. Predictions require `allow_estimates` in
  detailed search. Downloads, incremental updates and new trips are
  outside this interface.

**Format 5 added realtime identity.** Timetable calls expose the original
GTFS `stop_sequence` for repeated stops and nonconsecutive numbering.

- [Write Parquet or CSV](docs/export.md) directly from a resident
  matrix or accessibility query. Use `--output-dir` to opt in on streams.
  Default builds include Parquet with Snappy. Disable default features
  for a minimal Rust library.

- Inspect a GTFS ZIP with `viafold validate` or `validate_gtfs` before
  compiling a street network. See [exit codes](docs/installation.md#check-one-feed-before-building).

- Native CSV exports reject name collisions and shape mismatches before
  writing files. Names must be unique ignoring ASCII case.

- Enable `limits.extended_hours` for service after 24:00 on the given date.
  Default bounds remain unchanged.

Frequency-based analysis now shares work across identical timing
templates while preserving every seeded departure offset.

Transit analysis can now walk to stops directly on the street graph,
without preparing a second copy of its edge costs for each call.

Short-budget transit analyses can now use a single reverse walk search
per projected destination. Exact walking filters remain in force.

The [advanced analysis guide](docs/advanced.md) explains how to inspect
a network, compare service changes and fares, and interpret arrival grids.

Install the typed Python package and command together from a local
platform wheel or use Cargo for the CLI. See [installation](docs/installation.md)
and [Python](docs/python.md) for executable examples and cancellation.

Use `viafold serve NETWORK.viafold` to share a graph locally. The CLI
also supports `--version`. Embedded users may disable HTTP dependencies.
See [HTTP](docs/http.md) and [operating limits](SECURITY.md).

The build command now rejects an existing output even if another process
creates it during compilation. Use a filesystem that supports hard links.

**Format 4 introduced transfer rules.** Each transit graph has a single
declared agency clock. Detailed searches apply stop, platform, route
and trip minimums and prohibitions. See [the scope of transfer
rules](docs/protocol.md#calendars-and-transfer-rules) for the current
analysis and journey policies.

Local verification includes protocol examples and manual links. Use
uv with Python 3.13 for the documentation check.

Use `via` for ordered visits with full stays and inclusive start windows.
All detailed candidates now include numeric departure and arrival seconds.

An explicit `direct_walk_s` may extend or shorten a standalone
walk. The trip horizon and walks to and from transit still apply.

Walking isochrones now skip unusable stops and stream their improvements
into bounded tiles, with a hard cap on retained cell linkages.

Use `reach` to export cumulative GeoJSON isochrones for all four modes.
One surface serves all requested cutoffs and percentiles.

Use `accessibility` to count or discount opportunities at multiple
time thresholds in a single search.

Matrix rows include a percentile. Use optional sampling windows to
report several percentiles without separate searches.

Turn-aware walks keep milliseconds until a complete leg reaches
the timetable. Dense stop areas now use the full walking budget in
this mode.

Use `plan` for multiple journey choices and `snap` to inspect street
projections. Route and matrix requests accept four modes and an optional
connector limit. Street-only builds need no timetable.

Walks now distinguish crossing signals
from car signals. Experimental metro boarding links require an explicit
opt-in. A matching OSM identifier remains an assumption.

Detailed journeys now filter estimated
endpoints by default, identify their source when allowed, and return
passenger names and service IDs. Use the optional [timing
policy](docs/protocol.md#detailed-route) to control interpolation, boarding,
transfers and metro access. Matrix clocks retain the original sampling rules.

Use `info` to check graph coverage and `timetable` to audit a single
vehicle against GTFS in stop order.

Set `policy.walk_intersections` to account for pedestrian turns, signals
and the routed time of walking transfers in detailed searches.

Detailed searches reuse a bounded schedule index without caching passenger
coordinates. Deadline searches reuse street work and return the final second through
forward replay. Seeded frequency matrices share one draw plan per query.

Rebuild legacy graphs from the source PBF and GTFS archives. The new
file records walking rules and transfers, and reconstructs last-mile
distances on demand. The production library uses a focused Rust kernel. The standalone demo no longer requires vendor data.
The model is available at `viafold::model`.

Rust preview. Build a reusable graph from OSM and GTFS, then
stream walking and transit matrices and individual journeys in one
process. The [protocol](docs/protocol.md) is experimental. Use static
single-clock service data and inspect quality flags before relying on
results. The initial prototype had no supported production migration.
