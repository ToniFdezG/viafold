# Viafold documentation

Use one street and timetable graph for journey planning, service
evaluation and network analysis. Pick a question to get started.

**[Work through a trip](first-journey.md)** · [Illustrated calculations](computations.md) · [Install Viafold](installation.md) · [Upgrade safely](upgrading.md) · [Migrate an existing workload](migration.md) · [Protocol](protocol.md)

## Compute a multimodal travel-time matrix in Python

[Install from PyPI](installation.md#from-pypi) and [try the offline example](python.md#try-a-matrix-offline).
[Map both departures in Jupyter](installation.md#open-the-notebook)
and check what happens when you miss a transfer by one second.
For the command line, run the same trip in [Docker](docker.md) or
[from the ZIP](installation.md#try-the-bundled-cli-example).
Check the [two departures and the missed appointment](first-journey.md#compare-a-departure-with-a-deadline).
Then [prepare local files](installation.md#your-first-network)
and replace the synthetic points with longitude and latitude in that order.
For a coding assistant, [install the task skill](agents.md) and check
the answers against the same example.

## Plan a journey

| Question | Guide | Result to check |
| --- | --- | --- |
| Which lines serve this stop? | [Find stops and lines](catalogue.md) | Feed, local ID, date, service and import exclusions |
| Can I reach the platform in time? | [Walk to a stop](protocol.md#walk-to-or-from-stops) and [check its board](protocol.md#check-departures-and-arrivals) | Direction, walking seconds, margin and boarding permission |
| Can I make a connection without stairs? | [Station paths and access profiles](stations.md) | Directional steps, declared accessibility and missing evidence |
| How late can I leave? | [Departures and deadlines](protocol.md#detailed-route) | The last feasible departure and arrival, including the final walk |
| When can I catch a different vehicle? | [Journey windows](protocol.md#sample-a-journey-window) | Distinct itineraries across a range of departures or deadlines |
| What if I prefer fewer changes? | [Compare journeys](protocol.md#compare-alternatives) and [through services](protocol.md#staying-on-board) | Walk, arrival time and actual boardings |
| Can I keep several appointments? | [Visit an ordered sequence](protocol.md#visit-a-sequence) | Arrival, opening time, stay and final deadline |
| Did the timetable change? | [GTFS Realtime](realtime.md) | Snapshot date, alerts, cancellations and predicted events |

## Analyze a network

| Task | Use | Unit or output |
| --- | --- | --- |
| Trace passenger demand through transfers | [Passenger assignment](assignment.md) | Loads by segment, departure, line and stop, plus vehicle occupancy |
| Split riders across parallel services | [Frequency assignment](frequency-assignment.md) | Expected waits, transfers and pooled loads |
| Check scheduled service and fleet needs | [Service and fleet](service.md) | Departure gaps, running time, simultaneous and distinct vehicles |
| Compare departure windows or headways | [Sampled matrix](protocol.md#matrix) | Whole minutes per percentile |
| Check many fixed times or deadlines | [Journey matrix](protocol.md#journey-matrix) | Departure, arrival, duration, walking, boardings and status |
| Reduce journey output | [Duration only](protocol.md#duration-only) | Elapsed seconds and status per pair |
| Count jobs or services within a budget | [Accessibility](protocol.md#accessibility) | Weighted totals by cutoff |
| Choose sites and measure local supply | [Facility planning](facilities.md) | Coverage, assignments, travel time and supply per resident |
| Map reachable areas | [Reach](protocol.md#reach) | A sampled surface and GeoJSON contours |
| Measure the effect of closing a line | [Service change example](first-journey.md#measure-the-effect-of-a-closure) | Two sets of scores on one graph |
| Change streets, service or fare assumptions | [Advanced Rust operations](advanced.md) | Isolated scenarios, fare choices and individual samples |
| Save large batches | [Export tables](export.md) | Typed rows, including missing values |

## Build and operate

Use the [public Docker image](docker.md) for the offline CLI or a
[private Compose service](docker.md#serve-on-a-private-compose-network)
with a persistent graph volume.

1. [Validate the inputs and build a graph](installation.md#your-first-network).
   Check [projections](protocol.md#check-projections), [service dates](protocol.md#calendars-and-transfer-rules)
   and the [agency clock](protocol.md#convert-a-service-clock). Use
   [extended or adjacent days](protocol.md#overnight-trips) for night service.
2. Open the graph with [Python](python.md), the [command line](protocol.md),
   [Rust](../examples/transfer.rs) or [a local HTTP service](http.md).
   Each independent graph owner loads a separate copy. [Python threads](python.md#share-one-graph-across-threads)
   and separate programs can query the same running service. To share
   resources across networks, [configure a directory of graphs](graphs.md).
3. [Validate requests and complete responses](protocol.md#validate-a-routing-request-or-response)
   against the [routing schema](../schemas/routing.schema.json).
   [Recover from an error](installation.md#recover-from-a-failed-request).
   [Investigate a discrepancy](accuracy.md), [measure resource use](measurements.md)
   and [check the graph migration notes](../RELEASES.md) before upgrading.

## Evaluate a migration

Use the [roadmap](../ROADMAP.md) to find the current limits, then
check the [direct comparisons with r5r and OTP](reference-checks.md).
Review the request policy and missing journeys before interpreting
process timings.

## Develop Viafold

Start with the [project checkpoint](../ROADMAP.md#project-checkpoint)
for the current release status, verified results and next investigations.

Read the [architecture](../ARCHITECTURE.md) and [source map](../THIRD_PARTY.md).
The [contribution guide](../CONTRIBUTING.md) covers local checks, packaging
and test coverage. Run `cargo doc --locked --workspace --no-deps --open`
from the checkout for the generated Rust API reference.
To distribute Python and the command, follow the [release procedure](releasing.md).
Open the [performance history](https://tonifdezg.github.io/viafold/)
to compare a commit with its parent or a release on the same host.
[Reproduce a measurement](performance.md) and check the answers.
Compare [native journey searches](measurements.md#compare-native-journeys)
or [matrix kernels](measurements.md#compare-native-routers) on the same inputs.

[Project home](../README.md) · [Security](../SECURITY.md) · [Engineering log](../CHANGELOG.md)
