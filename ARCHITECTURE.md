# One resident network

```text
OSM PBF + GTFS ZIP(s) --> Viafold build --> versioned network file
                                                    |
                                               Engine::load
                                                    |
                          +-------------------------+------------------+
                          |                                            |
                 borrowed matrix query                        borrowed trip search
                 one time per sample                       seconds + replayed legs
                          |                                            |
                 bounded origin chunks                  VIGO model and shape checks
                          |                                            |
                 row callback + end                        candidate / empty / error
```

[Engine](src/lib.rs) owns a single logical Viafold network for both
operations. The application can share the engine by reference. The CLI
does not spawn another service or load a VIGO City. It does not keep a
second copy of the timetable for detailed journeys. Viafold adapts typed
journeys and geographic calculations from VIGO. An exhaustive enumeration
checks the tiny scheduled feed in [integration tests](tests/support/vigo.rs).

## Last-mile distances

The [kernel](crates/kernel/src) computes the 1 km transfer neighborhood
of each linked stop once and retains the nearest eligible stops by
pattern. A destination lies on a street edge. Each endpoint can lead
to it with a different final distance. The
[reverse search](crates/kernel/src/transit/last_mile.rs) follows incoming
pedestrian edges from each endpoint independently. It preserves directed
access, nonzero edge costs and the ban on consecutive stop connectors.
The two states at a vertex distinguish whether the previous edge was a link.
Both respect the inclusive 2,000,000 mm radius **before** adding the
final distance along and away from the destination street. Merging
sorted stop IDs preserves reference tie order. Off-street points still
use their own connector, envelope, speed and walk budget.

A FIFO cache holds at most 8,192 vertex rows and 2,097,152 stop-distance
pairs per graph. At eight bytes per pair, the payload limit is 16 MiB.
Row metadata, in-flight references and worker scratch are additional.
A query with all misses does more work than a warm query. Cache eviction
only changes cost. It never removes a reachable pair. Dense grid surfaces
stream a forward tree per stop instead. The file stores the walking
model radius in place of citywide distance trees.

## Where resources go

- [Build and load](src/lib.rs) use a single PBF reader and versioned
  section storage. Build once on trusted data. The CLI requires
  a fresh file name. The library's save method replaces its target
  atomically. Use a single writer. Do not assume compatibility between
  format revisions. Rebuild legacy Peabiru graphs. Preserve the feed filenames and loading
  order, which can affect ties, with the input manifest.
- [Matrices](src/matrix.rs) turn a cell budget into whole origin chunks
  and move the engine's result vector into the row producer. Live result
  size scales with a chunk, independent of the number of departure times.
  The routing engine can retain scratch and intermediate rows. Very small
  chunks increase repeated destination preparation. The walking search
  avoids retaining contraction hierarchies for multiple speed choices.
- [Routing](src/search.rs) uses one point pair and one worker. Forward
  search asks for arrival time as the single criterion. Reverse search
  shares setup across a grid of minutes, reads the actual costs of all
  departure samples and narrows the last feasible minute to a second.
  A scheduled wait or direct-walk slack suggests a cutoff. The search
  checks actual candidates, retains the latest feasible witness and
  bisects any unresolved interval. It never advances an itinerary by
  shifting its timestamps.
- [The stream](src/main.rs) reads one bounded line at a time, writes
  borrowed rows to a buffered sink and flushes at request boundaries.
  Backpressure limits output accumulation. Callers must bound the number
  of simultaneous library calls themselves. There is no global RSS cap.

## Accuracy contract

A transit matrix uses an independent one-minute window, one seeded draw
and P50 for each requested second. A longer percentile window would
change the question. Missing pairs remain explicit. Matrix minutes are
unsuitable for checking tight deadlines. Detailed journeys use seconds,
expected waits for frequency service and exact timetable times where
identified. A sampled duration can differ from a reconstructed journey.

The reverse search assumes FIFO earliest arrival with waiting allowed.
The earliest tested departure equals the deadline minus the full trip
budget. Within that interval an earlier traveler can wait for any later
feasible trip. A separate cap on waiting, a change to the routing model
or a non-FIFO source would require a new proof and new tests. The one
minute of internal trip-limit margin compensates for a strict upstream
stop cutoff. The final candidate must still meet the original inclusive
clock, boarding count, walking limit and total duration.

[Conversion](src/journey.rs) checks the sum of legs and waits and preserves
feed-scoped stop, route and trip IDs. [Shape checks](src/shapes.rs)
trim a full access edge at the network's own snap when it lies on the
reported geometry. They keep unverified off-street connectors separate.
A line that cannot be reconciled with an endpoint can be withheld without
changing any clock. Geometry is insufficient evidence of accessibility.

## Integration boundary

Unsupported areas include real-time updates, fares, full alternative
sets, cross-day detailed windows, civil-clock transitions, multi-zone
routing and end-to-end itinerary validation. There is no automatic routing
fallback. Compare complete days offline before switching an application.
Key caches by the exact engine, graph revision, feed order, service clock
and all query options. Switch an entire revision together and retain a
known-good graph for rollback. Keep consumer-specific code in its own
repository.
