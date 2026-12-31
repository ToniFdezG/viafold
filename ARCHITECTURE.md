# One resident network

[Engine](src/lib.rs) owns a [Network](crates/kernel/src/network.rs).
Each request takes a [calendar view](src/calendar.rs). It borrows
the base graph or holds a reference to an adjacent-day timetable.
Both views share the same street allocation.

<picture>
  <source media="(max-width: 780px)" srcset="docs/assets/network-narrow.svg">
  <img src="docs/assets/network.svg" width="100%" alt="Three calls on one network. RAPTOR stores three durations per stop and returns 34 minutes to B at p50. At 07:55 the label search returns 2,101 seconds. Replaying B through X to A recovers two rides.">
</picture>

## Trace a request

Follow the [two-bus example](docs/first-journey.md) through the
Rust methods below. Arrows mark selected steps for scheduled transit.
The CLI stream and [HTTP server](docs/http.md) call the cancellable
forms of these methods through the same [dispatcher](src/bin/viafold/wire.rs).
Each worker owns the temporary arrays shown below the method names.

1. [`matrix`](src/matrix.rs) prepares a [TransitBatch](crates/kernel/src/transit/matrix/batch.rs).
   [RAPTOR](crates/kernel/src/transit/raptor.rs) scans three minutes
   **backwards** from 07:57. Slot `s * n_iter + k` stores seconds from
   departure `k` to alighting at stop `s`. A dash at A means
   there is no vehicle arrival. The passenger walked to that stop.
   Read across B to see how leaving earlier adds waiting time
   for the same bus. The
   [reducer](crates/kernel/src/transit/matrix.rs) adds egress and
   ranks each destination separately. The median for B is 34 minutes.
   The callback borrows the row of optional whole minutes.
2. [`journey_matrix`](src/journey_matrix.rs) calls
   [`journey_times`](crates/kernel/src/itinerary/options/clocks.rs).
   At 07:55 the [search](crates/kernel/src/options/search.rs) starts
   from service second 28,500. Each entry in `arena` records a partial
   path. Index 0 is an access label at A with no predecessor.
   The winning chain reaches platform B at 30,600. One more
   second on foot gives 30,601 − 28,500 = 2,101 seconds.
   `JourneyCell::Found` retains both clocks, walking time, boardings
   and estimate status. For [`journey_durations`](docs/protocol.md#duration-only)
   the same selected label yields 2,101 seconds and an estimate flag.
   Neither result requires leg geometry.
3. [`route`](src/search.rs) enters the same label algorithm through
   [`trip_options`](crates/kernel/src/options/mod.rs). The
   [`path_of` function](crates/kernel/src/itinerary/options.rs) follows
   the selected label's `back` links from B to X to A. These indices
   (2, 1 and 0 here) must remain valid even after another label wins
   at the same stop.
   A separate `next` link threads competing live labels **at one stop**.
   The [journey builder](src/journey.rs) returns the four legs in
   travel order with their timing and geometry evidence.

For an arrival deadline, the [deadline search](crates/kernel/src/options/deadline.rs)
checks departures with the forward algorithm. See the [accuracy contract](#accuracy-contract)
and the [independent timetable enumeration](tests/support/timetable.rs).
A sampled percentile cannot certify that a connection is feasible.

## Graph lifetime

`Engine::build` returns a usable engine. `save_new` writes a versioned
`.viafold` file. `Engine::load` opens it without rebuilding from OSM
and GTFS. Keep a stream or server open to reuse one loaded engine.
Separate processes each need memory for a graph. To bound result
storage, [stream or export rows](docs/export.md).

For replaceable operator files, [open a pinned revision](docs/installation.md#pin-an-open-graph)
and admit the saved length before decoding. The same header checks
apply to byte slices, regular files and [open descriptors](crates/kernel/src/saved/file.rs).
A revision describes the published bytes. Validation of the section
tables and checksum still happens during loading.

### Independent networks on one listener

The [selector](src/bin/viafold/http/selection.rs) looks up an opaque
ID in the immutable [manifest](src/bin/viafold/http/graphs/manifest.rs).
Only the operator supplies paths. Admission precedes body reads. Each
[admitted call](src/bin/viafold/http/graphs/mod.rs) runs on a blocking
worker, decodes the query, then reserves the selected graph's scratch
space. Under the directory mutex it takes one of three paths.

| Slot | Reservation | Next step after releasing the mutex |
| --- | --- | --- |
| Resident | Query | Read the pinned view after checking freshness |
| Loading | Query | Wait for that [load result](src/bin/viafold/http/graphs/flight.rs) and check disconnection every 5 ms |
| Cold | Query, resident and load | Open the file once, validate, publish and wake the waiters |

The [memory ledger](src/bin/viafold/http/graphs/memory.rs) reclaims
only idle revisions. Under pressure it first checks whether the sum
of their reservations covers the shortfall. In order of least recent
use it moves whole reservations to the new caller. Only the remaining
shortfall comes from the free pool. Concurrent readers can still spend
the other free bytes. After releasing the lock the caller drops the
retired graphs, returns any surplus from those reservations and
only then starts work. The last reader of a replaced revision releases
its reservation after dropping the engine. A search never holds the
directory lock.

A [refresh](src/bin/viafold/http/graphs/refresh.rs) pins the old
revision before opening its replacement. An unchanged header permits
reusing the static base. A snapshot check reserves temporary space
without evicting peers. A changed revision reserves both resident
and temporary space while the previous view is still charged. Publish
only if the slot still points to the original view and the configured
source clocks did not regress. Keep the last clocks across eviction.
One [admission pool](src/bin/viafold/http/admission.rs) covers loads,
searches and refreshes. Optional [limits on each ID](docs/graphs.md#limit-requests-per-graph)
live in the directory, outside the replaceable view. A [refresh
pass](src/bin/viafold/http/refresh.rs) tries both limits without
queuing. An embedded caller sets its own admission policy.

Give each waiting request a ticket in arrival order. Keep one ordered
queue per limited ID and one for the remaining calls. Index the oldest
ticket from each queue with spare local capacity. Releasing a worker
assigns it to the smallest indexed ticket and returns the waiting
places in the same critical section. A single mutex protects counters
and queue membership. Wake the selected caller after unlocking. No
I/O, graph lookup or routing runs under this lock.

A permit belongs to a waiting or active request. Dropping it removes
the ticket if still queued. If the worker was already assigned, even
before the caller resumed, dropping the permit passes the worker on.
The [linear reference](tests/support/http_admission_model.rs) checks
the order by scanning the entire list of pending calls.

### Dispatch admitted requests

The event loop handles sockets, uploads, admission and probes.
[Blocking workers](src/bin/viafold/http/workers.rs) decode the
body, acquire the selected graph, search and write the response.
Start a thread only when assigned work outnumbers existing workers.
Include a thread still starting in the count. If the system refuses
the start, drop that job and its permit before returning HTTP 503.
Worker threads exit after ten idle seconds. The decision to exit
and the assignment of work share one lock.

An admitted query owns a permit through its last write. It may
briefly wait for a worker finishing the previous job to return
to the loop. This handoff is bounded by the worker count. It
does not add admission places or extend the queue deadline. One
background pass can be pending separately. Workers pick admitted
queries first. Single-graph refresh has an extra thread available.
A multi-graph pass shares the worker limit and still checks each
graph's admission before reading it.

No graph access, search or output holds the dispatch lock. A
failed job drops its channel. The worker can accept the next job.
[Tests](src/bin/viafold/http/workers/tests.rs) check failed starts,
the last handoff on shutdown, worker expiry and refresh order.

## Timetable rows

The [GTFS reader](crates/kernel/src/gtfs/feed/sequences.rs) stores calls
under each trip ID and shape points under each shape ID. Each call
refers to a source stop row. Resolve that row to a graph stop after
applying the feed namespace. A missing stop stays unresolved.

The [archive reader](crates/kernel/src/gtfs/zip.rs) gives each CSV
table to the [decoder](crates/kernel/src/gtfs/csv.rs) in blocks of at
most 128 KiB. For DEFLATE, 32 KiB of the same buffer hold the history
after the first block. The decoder carries unfinished fields, quoting
and physical line numbers across boundaries. It checks lengths in
UTF-16 units after trimming and decoding. A corrupt tail invalidates
the table. The compressed archive, typed records, current row and
header still occupy memory. Flex GeoJSON requires a contiguous buffer.

A checked build reads stops, routes and trips first. As the validator
reads `shapes.txt` and `stop_times.txt`, it also fills the routing rows.
Both readers charge the entries against their archive limits. Any
fatal diagnostic discards the partial graph. The remaining archives
still contribute to the refusal report in input order. The explicit
unchecked loader reads its own rows. [Import tests](tests/import.rs)
compare the saved bytes from both paths.

Preserve each occurrence until its diagnostics have been recorded.
A repeated stop or shape sequence keeps the last complete row,
including a blank distance. A group already in strictly increasing
order needs no sort. Reverse other groups, apply a stable sort by
sequence and keep the first row of each tie. [Reference tests](tests/reference.rs)
compare the saved graph, timing evidence and shape cuts on two
equivalent feeds with different row order.

### Arrival and departure storage

[Event times](crates/kernel/src/transit/events.rs) occupy one contiguous
block per trip. With `n` calls, the first `n` signed 32-bit seconds
are arrivals. If every departure equals its arrival, departures begin
at offset zero. Otherwise they begin at `n` and use a further `n`
values. Pickup, drop-off and clock evidence stay independent. The
storage decision never depends on the network, city or clock range.

An adjacent calendar shifts each stored value once. A prediction can
introduce dwell at a single stop. Before writing distinct clocks, expand
the private trip's single column into two. An update leaves unchanged
dates and the base snapshot intact.

A [matrix query](crates/kernel/src/transit/matrix/timetable.rs)
chooses one timetable for every origin and fare cap.

- Without fares, [range RAPTOR](crates/kernel/src/transit/raptor/scheduled.rs)
  borrows one block of clocks per active trip. It verifies the stop
  count before reading the first and last `n` clocks. It scans one
  vehicle per [ordered group](crates/kernel/src/transit/raptor/order.rs).
  Within a group the first boardable run reaches every downstream stop
  no later than its successors. A binary search finds that run. Another
  pickup can move the rider to an earlier run in the group. Distinct
  groups compete at every permitted drop-off. The winning group can
  change between stops on the same pattern.
- With fares, [McRAPTOR](crates/kernel/src/transit/mcraptor.rs)
  boards the first eligible active trip in the original order.
  At each stop position the [departure index](crates/kernel/src/transit/mcraptor/timetable/departures.rs)
  records the latest departure through each group of four trips.
  The final group needs no bound. These maxima never decrease,
  even when a later trip overtakes an earlier one. Find the first
  group whose maximum exceeds the arrival time plus boarding slack.
  If none qualifies, check the last group. Read at most four exact
  departures in order, then use the selected trip's original arrivals.
  A worker can try the previous group's location first, but it
  rechecks the bounds at the current position. Mixed patterns
  keep the general scan.
  A [loop](crates/kernel/src/transit/mcraptor/timetable.rs) can
  offer the same boarding stop several times. Scan the positions
  forwards to find each repeat. Scan backwards, clearing the first
  mark seen for each stop, to identify earlier visits with a later
  boarding opportunity. Only patterns with repeats and active trips
  keep these flags. One bit per graph stop suffices during preparation.
  The batch drops these marks before sharing the table with workers.

During [selection](crates/kernel/src/transit/raptor/selection.rs),
both searches validate every frequency pattern, including those
excluded by the caller. Their periods still consume seeded draws.
The graph records which patterns have periods and [checks those
flags on load](crates/kernel/src/transit/saved.rs). Scheduled-only
patterns need no headway validation. With no frequency periods in
the entire layer, origins also skip random generator setup. The batch
owns its selected window and draw plan. A cancelled batch cannot change
another reader's window.

The [scheduled scan plan](crates/kernel/src/transit/raptor/order.rs)
belongs to one service mask on one immutable transit layer. A filter
selects whole patterns. Predictions, scenarios and reloads start
with an empty cache. A new mask replaces the entry without invalidating
readers that still hold the previous plan.

If the trips stay in order at every arrival and departure, scan
them once in that order. A long dwell can reverse departure order
without changing arrival order. In that case check whether even and
odd ranks each have ordered departures at every stop. If so, the
latest departure through rank `i` is the maximum of its clock and
the preceding one. The first prefix whose maximum clears the boarding
margin ends at a trip the rider can actually board. It arrives no
later than any subsequent trip. No index columns are needed.

For other crossings, append each active trip in selection order to
the first group whose last trip precedes it at all clocks. Start
another group if none fits. Store the original ranks and group
boundaries. Scan groups in creation order. On tied arrivals the
earlier group wins. Within a group a tie keeps the first feasible
rank.

Allocate one block of borrowed clock references across the selection,
with one range per pattern. Size the block from cached active counts
or count the eligible trips where no plan is available. Reorder
references once per selection. If every trip is active and scheduled,
cached ranks index the immutable pattern directly. The graph's event
arrays stay untouched. Each origin reuses one set of pattern marks
across rounds, minutes and draws, clearing it before each use.
An [example](docs/accuracy.md#a-later-vehicle-arrives-first) shows
why the first boarding alone is insufficient.

The layer lock protects the service mask and calendar reference.
Each pattern has its own initialization lock. A completed plan needs
no lock. The 16 MiB cache payload includes the mask, slots, plans,
ranks and boundaries. Allocation overhead, reference counts and plans
pinned by earlier readers are additional. If the directory or a plan
does not fit, compute the same order locally. Mark a rejected plan
so readers can do this independently. A split plan needs at
most two 32-bit indices per active scheduled trip, plus headers.

For `n` active trips, stop grouping after
`n × (1 + floor(log2(n)))` pair comparisons. If that limit or the
16 MiB bound for a single worst-case plan is exceeded, scan each
trip independently. [Enumeration](crates/kernel/src/transit/raptor/scheduled/tests.rs)
checks arrivals. [Cache tests](crates/kernel/src/transit/raptor/order/tests.rs)
check cancellation, eviction, concurrent initialization and ties.

A new window can change which frequency templates the range search
visits. The whole feed still needs positive headways, even outside
the window.

Each search shares its [draw order](crates/kernel/src/transit/raptor.rs)
across workers, including entries excluded by route or calendar.
A worker owns the random generators and offsets for its origin.
A scheduled graph needs no offset slots. With fares it still samples
departure times within the window, so the stop buffer must include
every requested draw even on a scheduled graph.

The file always carries both columns. The [reader](crates/kernel/src/transit/saved.rs)
compares validated byte spans before decoding. See the [storage tests](crates/kernel/src/transit/events/tests.rs)
and [process measurements](docs/measurements.md#compare-timetable-storage).

### Trip labels

Each [timetable](crates/kernel/src/transit/labels.rs) stores block
identifiers and destination signs in one UTF-8 string with an array of
end offsets. Each trip refers to a value by a one-based index. Absence
uses zero. An explicitly empty value has a real index. Trip IDs have
their own fixed-length strings.

During construction, an index borrows at most 65,536 distinct values
from one feed or one saved timetable section. It clears before admitting
another distinct value. Two copies of the same text can then occupy
different slots. Always group vehicles by feed and resolved text.
Only the text and offsets survive in the graph and its immutable views.
The [reader](crates/kernel/src/saved/io.rs) checks counts, presence bits,
UTF-8 and character boundaries before exposing any string slice.
The file still carries complete values. See the [tests](crates/kernel/src/transit/labels/tests.rs)
and [process measurements](docs/measurements.md#compare-trip-label-storage).

## Street compilation

The [PBF reader](crates/kernel/src/osm/pbf.rs) visits the compressed
blocks twice by default. A [way compiler](crates/kernel/src/street/build/attributes.rs)
reads borrowed tags and keeps direction flags, speeds and classification.
The retained ways determine which nodes need coordinates. It counts references from every non-building way, including
ways excluded from routing. Only station and parking candidates and
turn relations retain their original tag strings in the default build.

If the caller requests [pedestrian perimeters](docs/installation.md#walk-around-an-outdoor-pedestrian-area),
first read relations and collect sorted, unique way IDs. A member can
lack any routing tag. The normal two passes retain these ways, candidate
relations and the nodes needed for validation. Last-occurrence filtering
still applies. Keep boundary restrictions in a spare bit of the node
attributes. [Validate one relation at a time](crates/kernel/src/street/build/areas.rs).
Each vertex must have exactly two distinct neighbours of the same ring
role. This accepts unordered ways in either direction and disjoint
rings without computing a polygon fill. After checking all relations,
the builder permits walking in both directions on eligible outer ways.
It drops unused members and relations before building the street pairs.
Normal component removal
can now see streets connected by the perimeter.

The [builder](crates/kernel/src/street/build.rs) reuses the coordinate
arrays and a temporary segment buffer. A way can split at an intersection
or an impassable node. A raised kerb or other barrier can remove walking
access on one segment without affecting the rest of the way. Resolve
these decisions after splitting. Retain the original node sequences of
relation members in ID order for [turn restrictions](crates/kernel/src/street/restrictions.rs).
The restriction compiler reads the adjacency preceding park-and-ride
splits. The final adjacency includes the new links.

### Street geometry in memory

The [street columns](crates/kernel/src/street/columns.rs) keep the same
pair and point numbers as the file. The representation depends only
on the values in each column.

- A way ID occupies four bytes when every signed ID fits in 32 bits.
  A larger ID promotes the column to signed 64 bits. Negative keys for
  station paths are exact in both representations.
- A pair points to a half-open range of intermediate points. The
  largest start determines the number of bits reserved for the start.
  The remaining bits of a 31-bit word hold the length. A set top bit
  indexes a separate list of long ranges. Keep both original endpoints
  when the table would take as much space as two words per pair.
- Each [point](crates/kernel/src/street/columns/points.rs) retains the
  low 16 bits of latitude and longitude. Groups of 32 points store the
  high bits once per consecutive run. Each group records the index of
  its first run and a mask of the positions where a new run starts.
  Counting the changes up to and including a point finds its high bits.
  A single lookup reconstructs both signed coordinates at the original
  precision of 10⁻⁷ degrees.

A directory entry costs as much as two high pairs. During construction
count matching neighbours within each group. Allocate packed columns
only once the running total exceeds twice the number of groups.
Otherwise keep the original point array.

During reload, the file stores all latitudes before any longitude. By
the time the saving is known, the decoder has already filled the low
column and the run prefixes. If the directory would cost at least the
saving, keep one high pair per point and release the directory. Fill
skipped prefixes from the back. A point at position `i` can only read
a run at position `i` or earlier, so the write cannot overwrite data
needed by any earlier point. With one run per point the columns need
no further work.

The [reader](crates/kernel/src/street/saved.rs) reuses the latitude
buffer as it decodes longitudes. It checks both axes across vertices
and intermediate points, including unused points left by splits.
A scenario that splits a street edits its own copy. Saving writes
the original columns in their original order, including empty and
overlapping ranges. See the [round-trip tests](crates/kernel/src/saved/tests.rs)
and [memory measurements](docs/measurements.md#compact-street-geometry).

## Street directions

[Street construction](crates/kernel/src/street/build.rs) assigns two
consecutive directed IDs to each segment, even when travel is allowed
only one way. Each vertex stores a sorted row of outgoing IDs. Flipping
the low bit gives the corresponding incoming edge with its own speed,
permissions and turn restrictions. A loop places both IDs in the same
row. Keep those IDs in ascending order to preserve tie breaking.
Vertex splits can change endpoints before the next rebuild. The reverse
iterator therefore checks membership in the row it is actually reading.

<picture>
  <source media="(max-width: 780px)" srcset="docs/assets/adjacency-narrow.svg">
  <img src="docs/assets/adjacency.svg" width="100%" alt="Vertex v1 selects outgoing IDs 1, 2, 4, 6, 7 between offsets 1 and 6. The incoming iterator yields 0, 3, 5, 6, 7 from that same slice. Both directions of the self-loop retain their order.">
</picture>

In this example, the [builder](crates/kernel/src/street/build.rs) places
the five outgoing edges of `v1` at `out_edges[1..6]`. The
[reverse iterator](crates/kernel/src/street/mod.rs) applies `e ^ 1`
to IDs 1, 2 and 4. Both loop IDs already occur in the slice.
Swapping them would visit 7 before 6. The bottom row is the iterator
output. Only the two upper arrays occupy space in the index.
[Adjacency tests](crates/kernel/src/street/build/tests.rs) compare
both orders with a full edge scan.

Counting down from the end of each row builds sorted rows in place.
For `V` vertices and `E` directed edges, one 32-bit adjacency index
uses `4 × (V + 1 + E)` bytes of array payload. Both search directions
share that index. The saved format already omits derived adjacency.

[Pedestrian permissions](crates/kernel/src/street/labels.rs) intersect
the usual access and one-way rules with directional foot restrictions
and [conveyor direction](docs/stations.md#check-the-direction-of-a-moving-stairway).
The builder clears bits on the affected edges before component pruning
and street linking. The same directed flags serve stop access, street
matrices, transfers and detailed routes.

The [builder](crates/kernel/src/street/build.rs) removes pedestrian
components with fewer than 40 vertices. A breadth-first search marks
a neighbour if either edge of a pair permits walking. This weak
connectivity test retains entrances and exits with no return path.
Only the size test looks across both directions. The pass uses one
bit per vertex, a FIFO of discovered vertices awaiting expansion and
40 vertex slots for a possible removal. Its time is linear in
vertices and edges. Car and bicycle pruning still use strongly
connected components. Bike connectivity also considers permitted
walking directions.

For a [one-way pedestrian segment](docs/stations.md#enter-and-leave-a-one-way-footway),
the [linker](crates/kernel/src/street/link.rs) considers the two
endpoints only. It compares squared distance, prefers an ordinary
projection on ties, then uses pair order and geometry order. A landing
occupies a normal split with both vertex slots set to the selected
vertex and both partial lengths zero. A two-way loop retains its usual
partial lengths. The predecessor points into the landing on access and
out of it on egress. This orients the geometry without traversing
either direction of the edge. Two landings on the same pair can use
the direct same-edge calculation only at the same vertex. Otherwise
the [street search](tests/streets/landings.rs) must connect them.

For [timed walking](docs/stations.md#walk-from-the-exact-end-of-a-street)
the [router](crates/kernel/src/street/p2p.rs) derives partial lengths
from a copy of the projection. At the final coordinates it checks
that every remaining shape point coincides with the end vertex.
A path that returns to the same coordinates after a detour still
charges the detour. The original projection remains the cache key.

A fixed stairway uses a spare code in the existing one-byte class per
pair. Splits inherit it. The public road classification stays `OTHER`.
A saved `viafold.osm_stairs` note distinguishes new builds from older
format 7 files that discarded this distinction. Its presence says
nothing about local map coverage.

For a detailed walk, a [time multiplier](docs/stations.md#allow-more-time-for-stairs)
of at least one preserves the transfer distance lower bound. On a
surcharge the planner routes selected transfers with the same costs
as the first and last walks. If a transfer takes longer, the planner
repeats the search with the corrected time. An alternative vehicle
can win. The stored distances and the sampled matrix stay unchanged.

### Station clocks and the transfer lower bound

A `PATHWAY` edge maps to a station pair through `-1 - pair_way`.
The direction bit selects the sign of a stair count even during a
reverse search. Each pair has one [timing rule](crates/kernel/src/transit/station/clock.rs)
derived on build or load. Ordinary street pairs carry no timing column.
Format 8 preserves source lengths and lift levels in the `STOP` section.
[Legacy graphs](docs/stations.md#reading-existing-graphs) keep their
original precision.

The transfer search retains separate cost and distance labels. For a
fractional pathway it adds `floor(ms × speed_mm_s / 1000)` to the cost
and the stored millimetres to the physical length. Rounding down
preserves the optimistic bound. The detailed planner replays selected
walks with the requested clock and repeats the search if a connection
no longer fits. Endpoint trees, matrix walk times, derived transfer
rows and the reverse service index distinguish the clock and speed
in their [cache keys](crates/kernel/src/transit/speed.rs).

## Street projections

[Projection](crates/kernel/src/street/link.rs) first looks for a
street within 300 m. A miss retries at 1,600 m. The smaller box used
to speed up the first query has a radius `r` of one eighth of a grid
cell in fixed-point latitude units. A winner in that box must have
squared distance strictly below `r²`. A tie or a better point then
has latitude difference below `r` and scaled longitude difference
below `r` after truncation. The box extends to
`ceil((r + 1) / cos(latitude))` in longitude. The search skips this
shortcut if that span could wrap or exceed the original envelope.
An empty result always triggers the full search.

A segment can be skipped when its entire latitude interval is farther
than the current best distance. Equality still competes. The winner
minimizes squared distance, then pair number, then segment number.
Repeated pairs and cell order cannot change it. [Projection tests](crates/kernel/src/street/link/tests.rs)
compare the indexed result with a scan of all eligible segments.

### Direct walks and bicycle rides

A projected point can be reached from either end of its segment.
The [street router](crates/kernel/src/street/p2p.rs) compares those
arrivals and, when possible, the path along one segment. A path
through a station can beat a straight walk at the requested speed.

To bound the time left, build a [second coordinate system](crates/kernel/src/street/p2p/plane.rs)
on the first eligible search. Keep the original coordinates for all
distances, projections and output. For each axis, lay out equal
intervals. Collapse every interval crossed by a station pathway or
by a traversable pair whose projected length exceeds its stored
length. Prefix sums map an original coordinate to the retained length
before it. The map is continuous, nondecreasing and has slope zero
or one in each interval.

Every pathway has zero displacement on this plane. Every other
permitted edge is at most as long as its physical length. By the
triangle inequality, the smaller distance to the two target vertices
bounds the remaining whole edges. Subtract a millimetre for arithmetic
rounding, divide by the fastest permitted speed and round down.
A cyclist can dismount. A terminal partial edge, connector or turn
can only add time. With slope costs the search uses elapsed time
alone. Stop when every pending lower bound exceeds the best arrival
or the inclusive time budget.

Each axis holds up to 65,537 four-byte offsets. The immutable street
graph owns both arrays. Street edits invalidate them together with
other derived indexes. They contain no request or timetable data and
do not appear in a saved file.

Without turn delays, fractional station times or a distance budget,
the [direct search](crates/kernel/src/street/p2p/direct.rs) needs up
to two arrival times per vertex. A label reached by a connector
cannot take another connector immediately. Keep a separate arrival
that can. Only the destination vertices need all competing incoming
edges for the final split. Searches with distance limits retain
non-dominated time and distance pairs, including the distance of the
last partial edge. [Tests](crates/kernel/src/street/p2p/tests.rs)
compare the resulting walks and rides with an unpruned edge search.

## Last-mile distances

The [kernel](crates/kernel/src) computes the 1 km transfer neighborhood
of each linked stop once and retains the nearest eligible stops by
pattern. A destination lies on a street edge. Each endpoint can lead
to it with a different final distance. The
[reverse search](crates/kernel/src/transit/last_mile.rs) follows incoming
pedestrian edges from the destination street. It preserves directed
access, nonzero edge costs and the ban on consecutive stop connectors.
The two states at a vertex distinguish whether the previous edge was a link.

For a total walk budget of at most 2 km, seed both endpoints in **one**
search with their initial distances along the edge. For each stop, this
computes the smaller of the two total distances. Every accepted path has
a distance to its street endpoint no greater than its total distance.
It must therefore already satisfy the independent 2 km endpoint cutoff.
Relax both roots before extracting a minimum. Reaching a root requires
at least one edge, just as in the forward search.

For a larger walk budget, search each endpoint separately. Apply the
inclusive 2,000,000 mm radius before adding the final distance along and
away from the street. Otherwise a cheaper but ineligible path to a more
distant endpoint could hide a feasible one. Merge by stop ID to preserve
reference tie order. Each point still uses its own off-street connector
and stop envelope.

Convert the walk budget to millimeters using the same integer speed as
the final filter. Round a combined search radius **up** to the next
250 m bucket. The final time comparison is unchanged. The cache key
identifies the graph vertex or endpoint pair with along-edge offsets
and the radius bucket. A FIFO holds at most 8,192 rows and 2,097,152 stop-distance
pairs per graph. At eight bytes per pair, the payload limit is 16 MiB.
Row metadata, in-flight references and worker scratch are additional.
A query with all misses does more work than a warm query. Cache eviction
only changes cost. It never removes a reachable pair. Dense grid surfaces
stream a forward tree per stop instead. The file stores the walking
model radius in place of citywide distance trees.

## Stations with fixed traversal times

The [station compiler](crates/kernel/src/transit/station) links street
vertices to directed station paths. One pair stores a path index instead
of a street way ID. The direction selects the signage and the sign of
the slope. The station table retains IDs, measurement evidence and
entrance rules once. Profile-specific pickup and drop-off permissions
are part of pattern identity. A closed vehicle cannot borrow a nearby
trip's permissions. The reader validates these rules and the
correspondence between station edges and the path table before use.

A fixed lift time or individual rounding per station edge breaks the proportionality between time and length
used above. After reaching a station edge, the [walking search](crates/kernel/src/transit/walk.rs)
keeps competing travel costs and physical lengths per vertex and
incoming connector state. At a fixed speed, it charges each published
second in units of millimetres per second and preserves horizontal
length independently. A later label can still extend a path when it
uses less distance. Both directions enforce the independent physical
cutoffs even on a short time budget.

At build time record which origins can reach a station edge within the
transfer radius. At other walking speeds only their transfers require
another search. Reuse that decision when changing speed. The monotone
queue holds elapsed cost, physical length and the incoming edge.
The first settled cost at a vertex is the result. For each connector
state only a shorter length can extend the search after that state
settles. The [distance oracle](crates/kernel/src/transit/walk/station_tests.rs)
checks both directions against every attainable length on a small
network, including ties and zero-length edges.

### Station transfer rows

A [stop index](crates/kernel/src/street/stops.rs) stores a small vertex
interval or a sparse map. Shared stop attachments have a list so that
a reverse lookup returns every stop. Each [transfer row](crates/kernel/src/transit/walk/transfers.rs)
contains the nearest stop on each pattern, with the original iteration
order for ties. The same reducer runs during construction and at query
time.

The reference table at 1 m/s stays available. A [speed view](crates/kernel/src/transit/speed.rs)
at any other integer speed in mm/s borrows unchanged rows. RAPTOR
requests additional rows when a ride reaches a marked stop and needs
a transfer. A completed empty row is a valid result. A cancelled
wait or search is distinct and never yields a partial row.

A [reverse search](crates/kernel/src/options/bounds.rs) needs a lower
bound between stops with active calls. For timed rows at an alternate
speed or clock, the [shared search](crates/kernel/src/transit/speed/lower.rs)
charges zero for station pathways and counts only outdoor millimetres.
It preserves pedestrian direction and connector rules. Dropping indoor
distance from the radius can only add candidates. The nearest platform
on a pattern can change with the clock, so keep every reached boarding
candidate. An entrance without service remains traversable.

The same pass also counts distinct vertices with attached stops,
including stops without service and any path back to the source.
These can affect the order of tied platforms even if the final
transfer row omits them. The count fits within the existing lower
bound cache budget. In the [timed search](crates/kernel/src/transit/walk/transfers.rs),
the first settled cost at each vertex gives its cheapest arrival.
Keep shorter paths available for onward travel until all counted
vertices have a price. The real distance limit can exclude some of
them. In that case, or without a count, finish the entire search.

The [forward search](crates/kernel/src/options/search.rs) reads an
already complete lower row before starting a new transfer walk. It
tries the optimistic costs against the same time limits, boarding
deadlines and destination bounds as a real transfer. With no fare
model it can also test the stop's live labels for dominance. Moving
the transfer later can only increase walking time and the earliest
boarding clock. The previous ride and the rules it triggers stay the
same. Fare dominance can depend on exact clock equality, so that
test is disabled when tracking fares.

Only if **every** target fails may the search skip the walk. Otherwise
it uses the exact row with the usual platform selection. An absent
lower row also requires the exact row. The test never inserts a label,
chooses a platform or changes a cache. [Boundary tests](tests/stations/timing.rs)
check the last feasible boarding second.

The graph lazily retains up to 2 MiB of slots and row payloads across
all alternate clocks. If the directory or a whole row cannot fit, use
the exact row for that request. This budget excludes the temporary
walk and the separate reverse search index. Replacing the transfer
data discards the bounds. Saved files contain neither cache. See the
[paired measurements](docs/measurements.md#alternate-station-clocks).

All speeds share a stop directory created with the first alternate
view. Each block of 32 stops stores its first slot number and a 32-bit
mask of marked stops. Counting set bits below a stop gives its offset
in the block. The eight bytes per block are separate from the lower
row budget. See the [concurrent measurements](docs/measurements.md#skip-impossible-transfers).

A graph keeps the current alternate clock and a bounded
[history of completed transfers](crates/kernel/src/transit/speed/history.rs).
Each key includes the station timing rule, millimetres per second and,
for fractional rules, the full speed. A new clock becomes current when
the latest pending reader completes its first exact row. A request
that needs no rows, or is cancelled before completing one, cannot
displace the current clock. A later hit does not change this order.

Up to four previous clocks share 512 KiB per graph. Charge the full
slot array and every completed row, including rows filled after a clock
moves into the history. Remove an entry that exceeds the allowance on
its own. If the total or count is still too large, evict the oldest
first. The limit excludes the current clock, shared positions, cache
metadata and rows pinned by active requests. An evicted reader can
finish but cannot put its table back into the history. The
[station workload](docs/measurements.md#retain-recent-station-clocks)
measures how often this avoids a new street search.

Cold computations share a single workspace. A waiting reader
checks its own cancellation token. Reads of completed rows bypass the
workspace lock. [Walking labels](crates/kernel/src/street/walk/labels.rs)
allocate a block of 64 vertices on first write. The workspace survives
only while a reader holds it. Changing stop geometry or pattern
membership creates new transfer data. Dated copies and predictions of
the same stop sequence can share the original memberships. See the
[measurements](docs/measurements.md#compare-station-transfers-at-different-walking-speeds).

Destination cache keys include walking speed when there are station
connections. See [the worked example](docs/stations.md).

## Walking from each origin

[Access on foot](crates/kernel/src/street/walk/frontier.rs) reads the street
adjacency directly for transit access. Plain walking and cycling
rows use the same search. Two arrival states per vertex distinguish
a street from a connector. Two consecutive connectors are
forbidden. A cheaper street arrival can take every continuation of
a connector arrival. Full edges retain second rounding, directional
slope and the exclusive time limit. Initial and partial edges keep
their own rounding.

A cycling row evaluates the direction, traffic stress and permissions
of each edge before charging for riding or pushing the bicycle.
Whether the cyclist arrived riding or walking cannot change the cost
of the next edge. The two connector states suffice. A car needs
its incoming edge to price a turn. Bicycle and car **access to
transit** still use per-edge state for the switch to walking.

A [street matrix](crates/kernel/src/street/router/rows.rs),
opportunity score or grid reuses one set of these labels per
worker. Read endpoints directly and keep the total in 64 bits
through the partial edges. A matrix rounds to whole minutes
before checking its time limit. Surfaces and opportunity scores
use a 32-bit clock with the largest value reserved for no path.

The [cost table](crates/kernel/src/street/router.rs) for a mode
holds one priced arc per directed edge. Build it on the first
traversal that needs it. Plain walking and cycling rows read edge
attributes directly. A query using a retained contraction hierarchy needs
only the speed and access policy. When a table is necessary,
workers in that call share one immutable array.

[Point labels](crates/kernel/src/street/walk/labels.rs) store both
states in blocks of 64 vertices. An untouched block reads as unreachable.
Each access worker and each reverse destination search owns its labels.
The first write allocates a block. Between origins, reset only the
directory entries used and reuse the allocation with fresh values.
Allow four bytes per potential block, space for the used entries and
up to one block per group of 64 vertices. An access search reads
selected stops and destination endpoints. Only walks that enumerate
results need a separate list of vertices in discovery order.

A 256-byte block suffices when both initial costs are in 0–65,534
seconds and the exclusive limit is at most 65,535 seconds. The limit
alone is insufficient because both ends of a split remain valid
beyond it. Compute all costs in 32 bits. Store the exact seconds
and reserve 65,535 for an unreached state. A
[queue of stacks](crates/kernel/src/street/walk/pending.rs) keeps
one index per possible second and recycles entries as they leave.
Process both seeds before the first pop. Nonnegative costs let the
queue advance without revisiting earlier seconds. Ties leave in
reverse insertion order.

If either check fails, keep 512-byte blocks and the radix heap for
the rest of that worker's origins. This also handles long walks
requested through the kernel. Egress and transfer distances remain
32-bit millimetres. Surface propagation reuses a full label array
across stop searches.

Both [matrix views](crates/kernel/src/transit/matrix/access.rs)
share origin linkage, collection in stop order and the request's
cancellation token. A worker owns the street buffers separately
from the direct and stop times. This lets a surface query release
its search state before propagating results to cells. Check for
cancellation before accepting a cached row and between groups of
1,024 edges, destination splits or stops during walking access.
Discard unfinished rows and clear pending edges on interruption.

## Walking to thousands of cells

A [surface](crates/kernel/src/isochrone/mod.rs) keeps every
requested percentile in ascending order. Each label points to the
[rank](crates/kernel/src/isochrone/layers.rs) it selects from the
sorted durations for a cell. With two scheduled departure minutes,
P10 and P50 both select the earlier duration. P90 selects the later
one. Street searches have one duration. Frequency and fare searches
include every draw when choosing ranks. The result uses four bytes
per origin, distinct rank and grid cell. Drawing a contour once for
labels at the same rank gives each label its own output polygon.

For a travel-time surface, run the timetable first. Each reachable stop
has a lower bound equal to its best arrival among all draws. Skip stops
that cannot improve the trip horizon. For each remaining stop, run a
forward distance search bounded by the lesser of the walking budget,
the time left after that best arrival and the original 2 km radius.
The final egress and journey cutoffs still apply to every draw.

A worker writes minima directly into a block of at most 8,388,608 integer
seconds (32 MiB), or a single cell for larger native sample counts.
Discard each stop tree after the update. A search crossing a block
boundary can run more than once. On a [multi-origin surface](crates/kernel/src/transit/walk/grid.rs),
workers start at different stops and visit the entire stop list.
Only the minimum duration per draw matters. Rotating that order
cannot affect ties.

Two origins can reuse a walk from a given stop when both have the
full walking budget left and the block contains the stop's complete
rectangle. The immutable query fixes the grid, links, speed, time
limits and station costs. Each [shared row](crates/kernel/src/transit/walk/grid/rows.rs)
holds only the reachable cell indices and walking seconds. Each
origin still adds its own arrival at the stop and applies its own
strict trip limit per draw.

A worker can initialize one stop while other workers fill different
stops. Readers of the same stop wait for that initializer and share
its cancellation token. The slots and walks have an 8 MiB payload
budget per query. Reserve space for the whole rectangle before a
search and return the unused space afterwards. A short horizon,
partial block or refused reservation uses the ordinary search.
One origin needs no table. All rows expire with the query.

The [grid cache](crates/kernel/src/isochrone/linkage.rs) belongs
to one street layer. Its key is the full grid extent, zoom and
street mode. A street change drops the directory. A clone shares
completed, immutable arrays. Readers can use a previous array
through eviction. Keep at most nine completed entries in order of
last access and 64 MiB of linkage payload per graph.

The first reader of a missing key links the cells outside the
directory lock. Up to nine distinct keys can be in preparation.
Other readers of the same key wait for [completion](crates/kernel/src/completion.rs)
with their own tokens. If the builder stops, a waiter can retry.
An oversized array goes to current waiters and leaves the directory.
Geometry, grid values, outstanding work and live references count
separately from retained bytes.

The compiler and surface reducer share a forward version of the
two-label walk search used for point egress. Tests compare both
directions against a separate per-edge implementation, including links
and directed paths.

## Facility analysis

[Facility planning](docs/facilities.md) has no separate graph. Its
[table](crates/kernel/src/location/table.rs) is a projection of one
demand-to-site cost per pair. The [request layer](src/facilities.rs)
accepts a single percentile or one detailed clock. It forwards borrowed
rows to the column builder. Detailed durations stay in integer seconds
until the cost model reads them as fractional minutes. A strict pair
requiring an estimate stops the study. Missing pairs occupy no slots in a site
column. Every column iterates demand indices in the same order. Candidate
evaluations can therefore run on different workers without changing the
summation order. Existing sites remain fixed.

For exact maximum coverage the [bounded search](crates/kernel/src/location/cover/exact.rs)
keeps one 64-bit candidate mask per demand point. Its incumbent comes
from the heuristic. A node is pruned only if the weighted union of
selected and undecided sites cannot improve it. Failure to finish
produces an error. Thread count and search budget do not change the
definition of coverage.

## Service planning

The [service scan](crates/kernel/src/supply/mod.rs) selects active
trips directly on the same timetable. A band reads a whole arithmetic
series with its occurrence count. The [fleet iterator](crates/kernel/src/supply/fleet/order.rs)
merges sorted scheduled departures with a heap of frequency cursors.
It reports runs to a sink and keeps summaries, current vehicles and
pending reservations. Sampling uses differences between grid indices.
The exact network peak uses a second-by-second sweep for dense departures
up to 2 MiB and a heap of in-progress trips otherwise.

[Distances](crates/kernel/src/supply/length.rs) use a lazy shared table
of at most 2 MiB per network, keyed by immutable pattern position.
Extra patterns use a table local to the current call. A clone shares
the distances. A derived timetable or graph load gets an empty table.
Caches never enter saved files. See [the worked example](docs/service.md).

### Shape distances

The [projection index](crates/kernel/src/itinerary/hops/projection.rs)
groups adjacent segments into at most 8,192 bounding boxes for the
current pattern. A stop can return to an earlier segment. The last
match supplies a distance bound only. A conservative gap test skips
whole groups, then the original projection compares candidates in
source order. Short lines and extreme inputs use a full scan.
Feed-supplied cuts bypass the index.

One scratch line holds the current hop. The [length calculator](crates/kernel/src/fastmath_trig/length.rs)
keeps the previous endpoint and a direct-mapped table of squared sines.
The full key is the absolute half-angle in binary64. A collision replaces
one entry after evaluating the same power function as a miss. The
table stays empty for traversals with fewer than 16 edges. It grows to 16 KiB, 256 KiB and 1 MiB at
16, 8,192 and 524,288 edges respectively. A traversal discards each
smaller table before allocating the next. Neither scratch allocation
survives the study. See the [shape comparison](docs/measurements.md#compare-shape-distances).

## Passenger assignment

The [sparse batch](src/assignment/mod.rs) and [dense clocks](src/journey_matrix.rs)
share preparation, including the calendar view, route selection and
endpoint projection checks. A batch groups duplicate demands for the
same clock index and pair. It restores input order before accumulating
weights. A failed clock never enters the load calculation.

The [tally](src/assignment/tally.rs) reads the selected vehicle by
snapshot index. Through trips mark an occupied interval on both patterns.
Only actual entries and exits create platform movements. Transfers
remain distinct when two feeds use the same local stop key.

Each interval contributes a weight between two stop positions. The
[sweep](src/assignment/flow.rs) pools identical intervals. It processes
their boundaries in order and keeps a tree of positive sums. On exit,
it clears one leaf and recomputes its ancestors. Subtracting a departing
group from the overall total can erase a much smaller group still riding.
For `u` unique intervals and `k` occupied segments the sweep takes
`O(u log u + k)` time and `O(u)` temporary space. A single interval needs
no tree. The [report](src/assignment/tally/report.rs) measures only
occupied patterns, retaining distances for one pattern at a time.
The [capacity table](src/assignment/capacity.rs) borrows the caller's
rule keys. Route rules scan pattern IDs once, trip rules scan schedule
IDs once, and each scan stops when all keys are found. A uniform limit
or mode-only plan requires neither scan. Validation space depends on
rule count. After routing, resolve one capacity per occupied departure.
For summaries, count the full length of each constant-load range at
once. Detailed trip rows expand those same ranges only when requested.
An expected headway never becomes an identified vehicle in this step.
See the [flow example](docs/assignment.md).

### Frequency assignment

The [stationary estimator](docs/frequency-assignment.md) shares the
calendar, transit filters, station paths and walking costs. Its
[supply pass](crates/kernel/src/itinerary/options/frequency/supply.rs)
counts exact departures by rank and clips headways without enumerating
every start. Process one band, then one distinct destination at a time.

For each remaining boarding count, [scan each line backwards](crates/kernel/src/itinerary/options/frequency/strategy.rs).
At a call, compare staying aboard with leaving for the destination or
for an earlier round's waiting strategy. A through service keeps the
same boarding count. Absolute arrival clocks let merged branches share
one predecessor for reconstruction. Only the previous round needs full
stop labels. Save the selected rides and indices of their successors.

At one platform, sort boardings by expected time after boarding.
If the current strategy costs `T` including waiting, another line
improves it exactly when its onward time is below `T`. The
[choice scan](crates/kernel/src/itinerary/options/frequency/choice.rs)
can stop at the first non-improving eligible line. If a
[transfer rule](crates/kernel/src/itinerary/options/frequency/transfer.rs)
changes the eligible set, repeat the choice at each distinct readiness
threshold. Between thresholds only the time spent waiting increases.

[Load the selected strategies](crates/kernel/src/itinerary/options/frequency/load.rs)
from the highest boarding count down. A successor always has a smaller
index. Flow can merge without enumerating all paths. The final choice
receives the residual weight. Verify selected transfers against directed
walks before accepting a solution. If a lower bound increases, discard
that destination's provisional flows and solve again. The verified
cost stays fixed across later solves in the same request.

Only [pickups reached from an origin](docs/measurements.md#limit-the-initial-boarding-choices)
can supply a first boarding. In the last round, skip lines without
one and stop the backward scan at their earliest marked pickup.
Continue to consider all later exits, including linked services.
For dense choices [partition by stop](crates/kernel/src/itinerary/options/frequency/order.rs)
before comparing times within a platform. Both ordering methods use
the same tie rules.

[Prepare the vehicle index](crates/kernel/src/options/search/index.rs)
with the active calendar and allowed patterns. A frequency assignment
can use the runs and through links without preparing reverse bounds
for a destination. A subsequent journey can add these bounds. Another
assignment at a different walking speed leaves them in place while
the vehicle selection is unchanged.

## Where resources go

- [Build and load](src/lib.rs) use a single PBF reader and versioned
  section storage. Build once on trusted data. By default the CLI
  requires a fresh file name. It calls `save_new`, which uses a same-directory
  hard link so only one concurrent writer can publish the name. The
  library's `save` method explicitly replaces its target atomically. Do not assume compatibility between
  format revisions. Rebuild legacy graphs from source. Preserve the feed filenames and loading
  order, which can affect ties, with the input manifest.
- [Graph reuse](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
  locks one target before [selecting inputs](crates/kernel/src/transit/input.rs).
  Feed order follows the importer. [Hash](src/build_cache/identity.rs)
  the raw basename and complete payload with separate lengths, using
  a 64 KiB buffer. On a miss, compare the exact bytes seen by the parsers
  with a separate pass over the files. Release the old graph before the
  new import. Recheck the selection and file metadata before [publishing](src/build_cache.rs).
  Derived graphs lose the reserved identity. Ordinary caller notes survive.
  Bump the import revision when a loader change could alter the graph
  without changing its storage version.
- [Graph loading](crates/kernel/src/saved/mod.rs) reads the street
  columns in blocks of up to 256 KiB. It fills paired coordinates and
  geometry ranges in place. The other sections reuse a single buffer,
  so the largest remaining section can still affect peak memory.
  A matching length on the open file allows a reservation of up to
  64 MiB per allocation. Larger arrays grow as data arrives. The reader
  checks section boundaries, padding, checksum and the end of the stream
  even if the file changed after the initial length check.
  Each [feed report](crates/kernel/src/transit/saved.rs) belongs to one
  input in the saved feed order. Import exclusions must add up by
  reason and fit a native count before the graph is exposed.
- [Route filters](crates/kernel/src/transit/routes.rs) validate feed
  and route IDs against the timetable before endpoint projection.
  The two RAPTOR variants and detailed searches select eligible
  patterns before building trip tables. Original indices, random
  draw slots and the network stay intact. The detailed search cache
  compares the full eligibility mask on every lookup.
- [Journey matrices](src/journey_matrix.rs) batch fixed departures or
  deadlines by origin. [Clock searches](crates/kernel/src/itinerary/options/clocks.rs)
  reuse street legs and reverse bounds across the clocks for one pair.
  The selected labels supply times and provenance without constructing
  geometry for each trip. Empty strict cells get a second pass that
  distinguishes missing service from estimated-only journeys. It changes
  only which events can be used, sharing all street clocks, transfer
  replays, timetable indices and bounds.
  The [matrix adapter](src/journey_matrix.rs) checks the original
  cell count and budgets before sharing results. Inside one dispatch,
  it keeps the first occurrence of each window and destination. Each
  origin block also has a distinct list of its linked origins. A pair
  of exact coordinate bit patterns keys each point after validation.
  Equal projections alone cannot establish equal connector times or
  station access. The adapter expands answers by the original indices.
  No result crosses blocks, requests, service dates or snapshots.

  The duration variant retains only a tagged duration per pair and
  clock. Both formats keep the kernel's destination-major search order
  and gather one output row at a time. An unlinked origin clears that
  row. Unlinked destination columns never receive a result. The duration
  encoder streams the seconds and two ordered index lists directly from
  that row. Facility studies consume the same tagged durations.
  [Sparse traces](crates/kernel/src/itinerary/options/clocks/traces.rs)
  retain the pattern, schedule, two positions and exact service clocks
  from each chosen label. The deadline search carries each feasible
  result across probes by value. A later unsuccessful probe can recycle
  the worker's arena without invalidating the earlier choice. The
  matrix reader captures just a clock and allocates no ride vector.

  A [journey window](src/journey_window.rs) pins one calendar view and
  two projections. It requests a trace at each sampled clock. Rank all
  successes, then assign one rank to each ordered sequence of pattern,
  trip, stop positions and continuation flags. Include the boarding clock
  only for a known instance. Shifts in an expected wait on one template
  cannot establish separate runs. Preserve each sample's status and rank,
  even beyond the response limit. Only the selected representatives need
  geometry. [Replay](src/search.rs) their winning departures forward under
  the original deadlines and check both clocks, positions, waits, rides,
  walking and evidence before exposing any candidate.

  The [dense walking path](crates/kernel/src/itinerary/options/clocks/grid.rs)
  prepares one exit per distinct destination and one access tree per
  distinct origin. Before releasing each tree, read all direct walks
  to the projected endpoints. Use this path only for walking at both
  ends with shared windows and a direct budget within the access
  budget. The product of distinct endpoints cannot exceed the number
  of pairs supplied. Assign whole destination columns to workers for
  deadlines when there are enough columns to use every worker.

  The [last layout](crates/kernel/src/itinerary/options/clocks/grid/cache.rs)
  holds projections and seconds on one network. It keeps up to 1,024
  points per direction and 512 KiB each for access legs, exit legs and
  direct durations. Keys and concurrent readers count separately.
  Reuse requires equality of all ordered projections, walking speed,
  stair factor, intersection rules, station policy and both time limits.
  Coordinate equality for zero-length trips is checked on the current
  input. Point coordinates, trees and timetable results stay outside
  this store. Street scenarios bypass it. A new complete layout
  replaces the old one. Dropping the network releases the store.

  Sparse or oversized work falls back to local walks.
  Each worker retains up to 1,024 origins and 512 KiB of access legs
  plus hash keys and one destination's egress legs and reverse bounds.
  A walking origin can also keep its starting edge ID and the four
  coordinate extrema of reached vertices (20 bytes before alignment).
  The [direct walk test](crates/kernel/src/street/p2p/area.rs)
  applies when the direct budget fits the completed access search.
  If both ends of a different street segment lie outside the extent,
  that walk cannot succeed. Otherwise the normal search computes
  the time, including turns and connectors. Using the full extent
  may cause extra searches for holes in the reachable street network.
  Origin entries beyond either limit bypass the cache. A new destination
  drops the previous entry before building bounds. Exact coordinate bits
  identify endpoints within a dispatch. These worker entries expire
  with the batch.
- [Shared departures](crates/kernel/src/itinerary/options/clocks/batch.rs)
  group pairs with identical origin bits and windows when at least
  two distinct destinations require movement. The group uses walking
  at both ends and a direct budget within the access tree. A walk
  compares the same-edge path with both last partial edges, including
  incoming turn states when needed. Each deadline still needs an
  individual forward check after the shared reverse prediction.
  [Reverse bounds](crates/kernel/src/itinerary/options/clocks/targets.rs)
  start from the least exit cost at each stop among the requested
  destinations. They can underestimate any individual continuation.
  A stop can be skipped only when even the best continuation fails.
  The worker keeps one set of bounds. Reuse requires equality of all
  ordered destination coordinates within the dispatch.
  One [forward scan](crates/kernel/src/options/search/sweep.rs) per
  departure reuses the egress index for the best eligible alighting
  label at each stop. A single exit walk adds the same seconds to
  every arrival there. Select the least total duration, then fewest
  boardings, then first label in insertion order. Direct walks win
  exact ties. Strict winners own their ride chains before any relaxed
  scan. If the measured walk lengthens a selected transfer, recompute
  the affected pair with individual bounds. Only first-probe corrections
  from that pair can seed its retry. Each worker may retain 1,024
  exit lists within 512 KiB of leg storage, one scratch list and
  1,024 directed transfer times per dispatch. Overflow recomputes.
  See [measurements](docs/measurements.md#compare-shared-departures).
- [Sampled matrices](src/matrix.rs) turn a cell budget into whole origin chunks
  and move the engine's result vector into the row producer. Live result
  size scales with a chunk, independent of the number of departure times.
  The [row allocator](crates/kernel/src/rows.rs) serves street and
  transit searches. It checks the row width and total size, reserves
  once and checks cancellation during initialization every 64 KiB.
  Each worker borrows disjoint slices of the final allocation and
  reuses its own scratch space. For variable-length results the
  slice holds one vector per origin. A single worker needs no queue.
  A multi-worker queue releases its lock before routing. An error
  closes the queue. Earlier rows can still report errors, so the first
  failing origin in input order wins. Cancellation discards the
  whole chunk.
- [Street searches](crates/kernel/src/street/router/rows.rs) use a
  scenario for the origin and base links for destinations. They
  deliver reachable times to the reducer in destination order.
  Street matrices apply the trip limit to whole minutes. Surfaces
  and accessibility use a finite second value below `i32::MAX`.
  Unreachable destinations keep their initial value. The search
  allocates per-worker street labels only for a linked origin.
  The walking search avoids retaining contraction hierarchies
  for multiple speed choices.
- A [transit batch](crates/kernel/src/transit/matrix/batch.rs) fixes
  the graph, calendar, modes, speed, policy, seed, and both ordered
  point axes. It links destinations once. With repeated departures it
  can retain direct seconds and stop access times by origin index.
  The cap covers 4,096 slots and 1 MiB of slot and value payload in
  total, excluding allocator overhead. A worker reserves a whole row
  before copying. An unlinked origin differs from a cache miss. An
  over-budget origin always runs the original search. The cache dies
  with the batch. Each frequency window selects from the full list of
  active templates and keeps their original random slots. No earlier
  selection, arrival label or percentile is reused.

- [Walking access](#walking-from-each-origin) stores seconds in 256-byte
  blocks when both initial costs and the time limit allow it. Each
  worker owns its queue and reuses the blocks across origins. Egress
  and transfer walks retain full-width distances.
- [Frequency draws](crates/kernel/src/transit/raptor.rs) use a shared
  schedule of headways with one flat draw buffer per worker. Every
  original entry consumes its draw, even when it cannot supply a ride
  in this window. A conservative time bound only trims the lists scanned
  in each round. The draw order, tie handling and seed stay unchanged.
  [Time-only scans](crates/kernel/src/transit/raptor/grouped.rs)
  collect boarding opportunities once per pattern from the previous
  round. For identical arrival and departure offsets, subtract the
  departure offset from each boarding clock. The next vehicle is
  nondecreasing in that threshold. Recompute it only for a new minimum.
  After boarding, the smallest base remains earliest downstream until
  another boarding improves it. Alight before boarding at each call.
  Different offset profiles can overtake one another. Merge their
  arrival minima by position before updating the stops, including
  repeated visits on a loop.

  The first vehicle alone can board one second early. For a period
  shorter than one headway, its first draw can also fall after the
  period ends. The last possible readiness is bounded by the larger of
  `end` and `start + headway` in template seconds. Scanning periods by
  start time preserves each draw's original slot. Unusual clocks,
  unrepresentable slots, path queries and expected waits retain the
  individual scan. The [differential tests](crates/kernel/src/transit/raptor/grouped/tests.rs)
  compare every stop and draw, including the exclusive duration limit.
- [Street search states](crates/kernel/src/street/p2p/labels.rs)
  keep the usual single state ID in the edge map. A second list is
  needed only if two alternatives survive on the same edge. Examples
  are paths with different turn restrictions and walks for which a
  longer path saves time but uses up a distance budget. Dominance and
  insertion order still decide which states and ties survive.

- [Car landmarks](crates/kernel/src/street/landmarks.rs) provide a
  lower bound on travel time for point-to-point driving. The first
  request runs forward and reverse searches from up to eight landmarks
  and a central seed. The searches share one unsigned radix queue and
  one distance vector. Selection uses full 32-bit times. Each search
  writes its two-byte column directly into the final rows. Saturation
  can weaken the bound but never increase it above the actual time.
  The network shares the rows until a street scenario invalidates them.

- [Stop boards](src/stop_board.rs) resolve one feed-local stop and
  [visit its patterns](crates/kernel/src/itinerary/source.rs) on the
  requested dates. The board keeps a bounded heap of the earliest
  events, using one candidate per occurrence of the stop in a trip.
  The size of an exact frequency series follows from the intersection
  of the query and the period. Count the whole series, then stop
  expanding it when the next event cannot enter the heap. Non-exact
  headways contribute one interval each and no invented clocks.
  The operation allocates no new timetable index or calendar graph.

- [Stop access](crates/kernel/src/itinerary/options/endpoints.rs)
  shares forward and reverse walking searches with detailed planning
  and journey matrices. It checks mapped gates, valid reverse paths
  and per-platform allowances. A static lookup stops before calendar
  filtering. Only after counting all reached platforms does it select
  the requested prefix by time and scoped ID, then attach metadata.

- [Stop lookup](crates/kernel/src/street/stops.rs) maps a reached
  street vertex back to its stop. Imported stop links usually occupy
  a compact range near the end of the network. The lookup stores only
  that range. When it spans more than four times the number of stops,
  the search switches to a sparse map. Each active planner uses space
  proportional to stops even on large rural street networks.

- [Walking to stops](crates/kernel/src/street/p2p/foot.rs) at whole
  seconds without turn delays uses one expansion per reached vertex. Each directed
  edge has a fixed nonnegative time. A first arrival over a connector
  cannot immediately traverse another connector. The first later
  unrestricted arrival may therefore expand the remaining links.
  Keep both partial-edge seeds, all accepted states, original queue
  order and the lowest incoming edge ID on an equal-time tie.
  [Differential tests](crates/kernel/src/street/p2p/foot/tests.rs)
  compare every predecessor in both directions.

  A [timed walk](crates/kernel/src/street/p2p/timed.rs) with turn delays
  or fractional station charges needs the incoming edge. Group the
  directed edge labels by the vertex from which the search traverses
  them. Allocate a row only when the search touches it. For each
  outgoing edge, the time after the turn fixes when the pedestrian
  enters it. Every subsequent traversal of that edge has the same
  remaining cost. Reject equal or later entries. A partial seed can
  supply a winning exit time but never an entry bound for a full edge.

  An unrestricted visit also gives an upper bound on when every exit
  has been tried. A later arrival beyond that bound can skip the row,
  since all turn and signal costs are nonnegative. An arrival over a
  connector cannot establish that bound for other connectors. Saturated
  entry clocks disable the shortcut. Store earlier arrivals even within
  one queue second. Leave old back pointers intact so any winning path
  can still be drawn. Distance-limited transfers need separate competing
  labels. See the [time and memory comparison](docs/measurements.md#time-limited-pedestrian-access).

- [Street paths to stops](crates/kernel/src/itinerary/options/endpoints/cache.rs)
  are shared by detailed plans and stop inspection on one immutable
  network. A key combines the complete street projection in integer
  units, direction, time limit, speed, intersection rules and stair
  factor. Each [trace](crates/kernel/src/street/p2p/trace.rs) keeps
  shared prefixes once. A forward trace also keeps the initial edge
  and four coordinate bounds of the **complete** search. Include
  seeds and all reached branches before retaining the exact paths
  to platforms. Recomputing the bounds from those paths alone could
  exclude a valid direct walk. The 20-byte extent also serves batches
  with one pair and multiple clocks. Other batches keep their own
  endpoint data. Station allowances and timetables are evaluated
  after lookup. New graphs and scenarios that change streets start
  with empty caches.

  Endpoint walks and verified stop transfers share one FIFO with up
  to 256 entries and 2 MiB of payload. A trace above 128 KiB or
  an endpoint search above 65,536 states bypasses storage. After
  the first 256 KiB or 256 entries only a key seen among the previous
  256 misses can enter. Count the retained data, including station
  step capacity. The admission list, keys, reference counts, in-flight
  readers and scratch memory count separately. A miss runs the complete
  search outside the store lock.

- [Exact entrance walks](crates/kernel/src/itinerary/options/endpoints/entrances.rs)
  run after street trace lookup. The immutable pathway table lazily indexes
  outdoor endpoints of explicit GTFS links by their original coordinate
  pair. It stores one 32-bit stop index per entrance. Adding links
  invalidates the index. Loading a graph starts with an empty index.
  At a match, seed a separate forward or reverse search at every matching
  entrance. Expand only active `PATHWAY` edges with the same clock, terminal
  restrictions and walking limit. Compare milliseconds per stop before
  applying station allowances. The winner supplies the path and the clock.
  No entrance state enters the street cache or the direct-walk tree.
  Reusable journey grids also compare the first matching stop index at
  each endpoint. On one immutable graph it identifies the entire group of
  coincident doors without retaining query coordinates.

- [Direct walks](crates/kernel/src/itinerary/options.rs) in a transit
  query can use the completed access search to rule out a second
  street search. If both endpoints use walking and the direct budget
  fits the access budget, any route to another segment must reach at
  least one of its ends. Keep the original search whenever an end is
  reachable or both points share a segment. This preserves fractional
  edge costs, ties and the reported path. If either stop list is empty,
  only a direct trip can succeed.

- [Detailed search labels](crates/kernel/src/options/search/frontier.rs)
  keep a four-byte head index at each stop. A live label links to an
  older one or the end of its stop's list. A self-link marks a record
  kept only for reconstructing paths. Pruning never changes a journey's
  predecessor. To board a new vehicle, count labels by stop and scatter
  their indices in insertion order. Mark patterns once in an ordered
  [bit set](crates/kernel/src/transit/bitset.rs) shared with the
  sampled router. Actual label and pattern counts determine the space
  needed. A through trip can have a terminal record outside every live
  list. See the [worker comparison](docs/measurements.md#compare-search-workspace).

- [Routing](src/search.rs) uses one point pair and one worker. Forward
  search asks for arrival time as the single criterion.
  [Walking ties](docs/protocol.md#prefer-less-walking) retain a later
  arrival with less walking at a stop and while riding. At the destination
  they compare boardings and then time on foot only after a clock tie.
  If a path with fewer boardings already wins on time and transfer
  eligibility, a shorter walk cannot outrank it at the next boarding.
  Apply the same ranking to bounds, individual exits and shared sweeps.
  A common exit adds the same walk to every label at that stop.
  When comparing exits at different stops, include that walk in both
  arrival time and the walking total.

  Reverse search
  reuses access, egress, timetable and lower bounds across second-level
  probes. The [reverse timetable scan](crates/kernel/src/options/search/reverse.rs)
  adds one boarding per round. It keeps two integer clocks per stop
  and a marker per pattern. Ordered trips can use binary search.
  Overtaking or different boarding evidence requires checking
  individual vehicles. Decreasing clocks disable this prediction.

  For a [frequency template](crates/kernel/src/options/search/reverse/headway.rs),
  subtract the arrival offset at each usable exit from its latest
  alighting time. Keep the largest resulting template start as the
  scan moves upstream. At each call, evaluate pickup **before**
  extending the set of exits, so a passenger has to move at least
  one hop. Apply the [period limits](docs/accuracy.md#invert-a-frequency-period)
  to the template start and add each pickup's departure offset. No
  departure list is needed. A half wait with exactly one positive
  margin needs a temporary third i32 per stop. First boardings and
  transfers then have different one-second adjustments. Discard
  this row before caching the two final clocks.

  A [through service](crates/kernel/src/options/search/reverse/through.rs)
  adds no boarding at the trip boundary. Start at a feasible exit on
  a receiving vehicle. Follow its dated incoming connections, updating
  earlier pickups on each source trip once per round. Check both
  terminal clocks and the required evidence even on closed platforms.
  A terminal is never a new transfer opportunity just because a rider
  can stay aboard.

  A [matrix worker](crates/kernel/src/itinerary/options/clocks/hints.rs)
  starts with the pair-specific prediction. On a repeated destination
  it can retain the latest boarding, latest alighting and fewest
  remaining boardings per stop across rounds. This scan cannot
  prune using any one origin. The lookup subtracts
  that origin's access and first boarding margin and competes with
  the direct walk. The worker keeps at most 64 rows and 512 KiB of
  data per destination, keyed by both window limits and the event
  eligibility policy. Changing the destination or finishing the batch
  drops every row. A full table falls back to individual predictions.

  A completed row bounds both kinds of forward state. After access
  or a transfer walk the next boarding must still be possible with
  the required margin. After a ride, the stop must still permit an
  exit walk, another boarding or a directed transfer. The reverse
  scan takes the latest time across ride counts and ignores stricter
  transfer rules. Walking estimates are lower bounds on the charged
  time. Therefore each limit can admit extra journeys. A clock equal
  to the limit is still feasible. Check direct walks separately.

  Record a stop's first reverse round, zero for an exit walk.
  Additional rounds can improve its clock without increasing this
  minimum. A directed transfer costs no boarding, and staying on board
  adds none. Saturate at 255 for longer chains. Before a forward
  alighting, compare this lower bound with the boarding budget left.
  The clock and boarding limits may come from different paths.
  They can rule out an exit but cannot certify one. A prediction
  for a single origin needs no extra boarding array.

  A dense all-deadline batch can skip the static lower bounds if the
  network permits a reverse scan and every row fits.
  Reserve nine bytes per stop per window, counting strict queries
  twice for a possible retry with estimates. The other cases retain
  static bounds and can still use any complete rows that fit.
  A worker without static bounds allocates no placeholder arrays.
  It can skip an exit whose latest feasible alighting precedes
  departure, even before inspecting the candidate vehicles.

  On a pattern with overtaking or different published clocks, find
  the last position with a feasible exit and the latest time across
  all such exits. These may come from different stops. Skip a vehicle
  if its first departure is later than that time, or it reaches the
  last possible exit before the search starts. Nonnegative dwell and
  travel times justify both checks. Still verify the individual
  vehicle's exit, pickup and clock evidence. See [the comparison with
  sorted departures](docs/measurements.md#compare-scheduled-scans-for-a-deadline).

  An individual deadline journey can use a complete row for its
  destination too. Keep this row only for the current pair.
  [Refinement](crates/kernel/src/options/deadline.rs) tests the next
  second first, if it lies within the interval. When that fails,
  test the proposed departure with the same full forward search.
  If either check contradicts the prediction, only forward evidence
  narrows the interval. Without a prediction the first feasible
  arrival suggests a cutoff. Bisection resolves the remaining seconds.

  [Path extraction](crates/kernel/src/itinerary/options/clocks.rs)
  reuses arrival labels only when the last probe was the winning
  departure. Every probe rewrites the arena. After an unsuccessful
  final probe, run the winning second again before following any
  back pointers. This keeps transfer corrections and geometry tied
  to one search. See the [clock example](docs/accuracy.md#verify-the-last-departure).
  Each probe bounds elapsed time by the remaining seconds to the
  deadline. Its exclusive intermediate cutoff is at most the deadline
  plus one second, so zero-length egress is valid exactly at the limit.
  The [reverse duration bounds](crates/kernel/src/options/bounds.rs)
  use a [monotone integer queue](crates/kernel/src/street/router/radix.rs).
  A mask identifies the next occupied bucket. A singleton leaves
  directly. When a bucket splits, equal keys still leave in reverse
  insertion order. All costs are nonnegative, so a path over the
  entire time budget can be discarded. Reuse the queue and distances
  for the walking objective if requested. Free both before counting
  boardings.

  The [static boarding bound](crates/kernel/src/options/bounds/boardings.rs)
  ignores the clock. Start from the egress stops with zero boardings.
  Process stops in order of increasing count. Alighting at position
  `j` permits boarding at any earlier pickup on the pattern. Charge
  one boarding there. A preceding transfer walk adds none. When a
  pattern first reaches its start, also visit the last position on
  each preceding through service at the same count. Process those
  links before taking the next stop from the queue, even at closed
  terminals.

  Each pattern remembers the furthest reachable alighting position.
  Its earlier pickups have already received an equal or smaller
  count. Only a later position can expose new pickups. Every stop
  enters the queue at most once and every pickup is checked at most
  once per pattern position. A [comparison with Dijkstra](docs/measurements.md#count-boardings-by-stop)
  checks both stop states. This remains a lower bound. Transfer
  rules or a missed departure can make the journey infeasible.

  The [service index](crates/kernel/src/options/search/index.rs)
  belongs to one immutable timetable. Its vehicle lists, continuation
  links, frequency periods, stop positions and minimum hop and dwell
  times depend on the exact active service mask, allowed pattern mask
  and interpolation policy. Changing any of these inputs rebuilds the
  index. A change to walking speed, station clock or transfer distance
  keeps these vehicle data. A different timetable after a prediction,
  scenario or reload owns a fresh index.

  [Incoming transfers](crates/kernel/src/options/bounds/transfers.rs)
  use one offset per stop, a final offset and one contiguous array of
  stop and millimetre pairs. Count eligible transfers in a first pass.
  Fill the array backwards in the second, moving each row's end offset
  towards its start. The two passes read the same immutable rows.
  Reverse insertion preserves the original order of sources and ties.

  Keep the largest distance admitted and the smallest distance
  excluded among served stops. Any limit at least as large as the
  former and strictly below the latter admits exactly the same links.
  Use zero for an empty selection and no upper limit if all links fit.
  A new walking policy inside this interval can share distances within
  the compiled table or within the shared station lower bounds. Never
  share between those sources. Rebuild if a station row needed exact
  pricing after the lower bound budget ran out. Each reader divides
  by its own millimetres per second. A policy change always starts a
  fresh destination store. See the [clock replay](docs/measurements.md#share-distance-arrays).

  Retain one complete index up to 16 MiB per graph. The
  [directory](crates/kernel/src/options/search/index/cache.rs) also
  coordinates up to eight pending builds. All pending pattern and
  service masks together may occupy at most another 16 MiB. This
  counts the full lengths even when two builds share a mask. These
  limits cover retention and registered keys. They exclude temporary
  copies, construction, destination bounds and pinned readers.

  A miss can join a pending build only with identical masks,
  interpolation, transfer rate, walking speed and transfer limit.
  Rates-only requests can reuse a finished journey index but never
  wait for a walking graph. Different keys can proceed independently.
  When registration is full, an unmatched request works privately.
  It cannot evict the resident entry. Prepare masks and indexes
  outside the lock and release displaced indexes there too.

  Each waiting reader checks its own cancellation token every five
  milliseconds while asleep. If the owner fails or cancels, wake the
  remaining readers to retry. Once complete, even an oversized index
  can serve the callers already waiting for it. Replacement does not
  revoke their references. See the [failure and capacity tests](crates/kernel/src/options/search/index/cache/tests.rs).
  [Index tests](crates/kernel/src/options/search/index_tests.rs)
  compare the incoming rows, stop bounds and reverse departure hints
  with independently prepared indexes.

  A repeat of the destination walk can use [stored lower bounds](crates/kernel/src/options/bounds/destinations.rs).
  Each active service index owns up to 64 destinations or 2 MiB of
  payload in insertion order. The index fixes vehicle eligibility,
  through links, walking speed, transfer distance and interpolation.
  A lookup also compares all charged egress legs, the boarding and
  transfer margins, time and ride limits and the walking objective.
  The clock remains free to change. Each stop has two rows, one
  after alighting and one before boarding. Each row stores a lower
  bound on elapsed seconds, boardings and seconds on foot. Reserve
  the largest integer in each field for infinity.

  When walking time is outside the objectives and its bounds are
  zero, a row can use two bytes for time and one for boardings.
  Finite values must fit 0–65,534 seconds and 0–254 boardings.
  Otherwise try three unsigned 16-bit integers per row. Skip storage
  when either the values or the 256 KiB entry limit rule it out.
  Charge the egress legs and both rows of every stop to the budget.
  On a hit, each reader pins the same immutable entry. Decode just
  the requested state outside the lock. Eviction removes the entry
  from lookup. Its memory is released when the last reader finishes.
  An unpruned search represents an all-zero bound with a stop count.
  A reverse probe using a timetable ceiling has no static rows.
  Keys, active queries and displaced indexes can add memory.

  On a repeated walk with no entry yet, [reserve the computation](crates/kernel/src/options/bounds/destinations/pending.rs)
  for that exact key. Up to eight distinct preparations can be listed
  per service index. Check the smallest possible representation and
  the key size against 256 KiB before copying a key. The listed keys
  can therefore hold at most 2 MiB of legs in addition to the store.
  Further misses and entries too large even in principle take the
  private search path. Key copies awaiting insertion and search
  scratch are private to each active request.

  A reader joining a reservation releases the directory lock. Its
  [wait](crates/kernel/src/completion.rs) checks its own
  cancellation flag and deadline at intervals of up to 5 ms, subject
  to scheduling. A producer can finish a reverse search and publish
  a complete result before observing its own cancellation. If it
  leaves without an entry or a value cannot be encoded exactly,
  waiting readers run independent searches. A new endpoint without
  a reusable walk skips this directory.
  Batches with many pairs keep their own per-destination bounds.
  One pair with several deadlines can hold a single reverse table at
  a time. Drop it before the next deadline. If no table fits, use the
  full forward search.

  [Active period bounds](crates/kernel/src/options/search/periods.rs)
  sort a private list of frequency templates by the first possible
  departure. Each block of 16 IDs keeps its opening time and the
  latest possible departure through the end of that block. A prefix
  maximum preserves overlaps. Two signed 16-bit bucket numbers cover
  the first and last possible seconds. Divide by eight, rounding down
  even before midnight. The first and last buckets extend to infinity.
  Intersect with the buckets of readiness through the last allowed
  second. This can admit extra templates. The exact boarding test
  still checks each retained period and the original IDs break ties.
  One block needs no index.

  Nonnegative running and dwell times also bound the latest useful
  boarding. Start at the inclusive arrival limit. A time-only search
  may tighten it to the best arrival so far. Subtract the minimum
  remaining time from this stop, excluding the initial delay already
  charged when boarding. Keep equality for tie breaks. Independently
  enforce the strict cutoff at intermediate stops. A final walk can
  finish exactly at the trip limit. Without the clock proof the search
  retains the full scan.

  A frequency vehicle with a checked template offset on a timetable
  with nonnegative running and dwell times cannot arrive before it
  boards. Drop boardings beyond the deadline. Scanning in boarding
  order can stop at an arrival already reached, unless every vehicle
  identity matters. Fall back to the full scan for unproven clocks.
- [Transfer paths](crates/kernel/src/itinerary/transfer_paths.rs)
  keep the ordered street edges and indoor steps for at most eight
  walking connections of up to 256 edges each. The same origin and
  destination pair reuses this evidence while selecting a trip and
  drawing it. The timetable still supplies the charged duration.
  Longer paths, overflow and advanced OSM link reports can use the
  full street replay.

  A second query on the same graph can reuse a successful transfer
  from the [shared walk store](crates/kernel/src/itinerary/options/endpoints/cache.rs).
  Its key uses the **ordered** stop indices, street speed, intersection
  costs, stair factor and station clock, including full fractional
  speed. The distance budget is always the same kilometre. Keep only
  the raw walk time, directed edge IDs and station steps. Apply stop
  allowances, published minimums, prohibitions, vehicle availability
  and boarding margins on each request. Skip retention on cancellation,
  failed walks, street scenarios and requests for OSM link lists.
  Detailed pairs and single-pair clock queries can use these traces.
  Multi-pair clock batches still use their own transfer tables.
  [Independent plans](tests/walk_reuse.rs) exercise two station layouts,
  four concurrent readers and changes to connection policy.

- [The stream](src/bin/viafold/wire.rs) reads one bounded line at a time, writes
  borrowed rows to a buffered sink and flushes at request boundaries.
  Backpressure limits output accumulation. Callers must bound the number
  of simultaneous library calls themselves. There is no global RSS cap.

- [The HTTP server](src/bin/viafold/http.rs) shares a fixed graph or
  [a directory](docs/graphs.md) across bounded blocking workers.
  It uses the same decoder, dispatch functions
  and response writer as standard I/O. It serves only loopback programs.
  The [listener](src/bin/viafold/http/transport.rs) reserves a connection
  before accepting a socket. This covers idle clients, header parsing and
  output delivery through the end of the connection. Each HTTP/1 request
  has a header deadline. Each blocked write uses its own stall timer.
  [Admission](src/bin/viafold/http/admission.rs) reserves an active
  worker before the application reads the body. Pending requests hold
  [queue places](docs/http.md#absorb-a-short-burst) until admission,
  cancellation or timeout. No graph revision is pinned while waiting.
  With queuing enabled, the HTTP driver shares the read half of the
  socket with an [upload monitor](src/bin/viafold/http/transport/upload.rs).
  One task races admission against a non-consuming peek. EOF releases
  the waiting places. If a byte arrives first, the monitor leaves
  it for the HTTP parser and stops checking until the request leaves
  the queue. No timer polls the socket.
  An active slot covers body reads, decoding, graph selection and production.
  A worker sends the status separately before streaming records through
  the [bounded queue](src/bin/viafold/http/output.rs). The worker releases
  the slot before a normal end of stream. [Both probes](docs/http.md#check-readiness)
  bypass query slots. Readiness tries the graph read lock once, checks
  the active timestamps and releases the lock. The event loop never
  waits for publication, opens an update or owns the outgoing graph.
  On a [stop signal](src/bin/viafold/http/shutdown.rs) the event loop
  drops the listener, then notifies the accepted connections. Each
  socket holds a receiver for its lifetime. The server waits for the
  last receiver to drop or one shared deadline to expire.
  See [HTTP and backpressure](docs/http.md) for admission limits.

- [Python query methods](python/viafold/_queries.py) share one
  [request encoder and response parser](python/viafold/_wire.py).
  The [stream client](python/viafold/_client.py) reserves one child
  for an entire response. A partial read closes that child. The
  [HTTP client](python/viafold/_http.py) reserves one place per
  reader before encoding, then takes a socket. Independent graph
  views borrow from the same pool. Each sends its own selector with
  every request, including the headers before a confirmed upload.
  The socket carries no graph selection between calls. A lock protects the
  connection count and idle list. No encoding, socket IO or decoding
  holds that lock. Only complete responses can return their socket
  to the pool. Closing a pool prevents new work while existing
  readers finish. The [service context](python/viafold/_server.py)
  owns a Rust child and reaps it on exit, including a failed startup.

## Accuracy contract

[Paired passenger queries](crates/kernel/src/itinerary/options.rs)
use one search for scheduled, frequency and priced journeys. Graph
build and reload record positive transfer minima and prohibitions.
A later inbound trip may be the only one eligible to continue. Keep
the incoming vehicle and stop until the next boarding decision.
Checking a completed itinerary cannot recover a lost connection.

[Sampling, margins and grouping](docs/advanced.md#choose-the-rust-itinerary-search)
are explicit request policies. The graph owns the [walk store](crates/kernel/src/itinerary/options/endpoints/cache.rs)
and service index. A street scenario bypasses the walk store.
Each worker owns the labels, fare progress and selected paths of
its search. Both driving directions read the same immutable
sequence of restriction edges in traversal order. The
[leg builder](crates/kernel/src/itinerary/options/reconstruct.rs)
uses the selected vehicle positions, transfer paths and boundary
times directly. Failure to recover a selected leg fails the batch.

The [boarding calculation](crates/kernel/src/fares/boarding.rs)
updates four values per traveler. They are the uncapped amount
in cents, last pattern, start of the discount window and number
of discounts used. Report the capped price at each leg without
replacing the running amount. The leg builder advances the state
once per boarding. A walk or a continuation on board keeps it
unchanged. For allowance comparisons a matrix also stores the
latest boarding time, with the original sentinel until a second
boarding. [Independent tests](crates/kernel/src/fares/tests/replay.rs)
check the price and the remaining allowance at every step.

[Sampled fare matrices](crates/kernel/src/transit/mcraptor.rs)
retain two lists per reached stop. One includes transfer walks for
the next boarding. The other keeps only alightings for transfers
and final durations. Both reference the same calculator progress
for a given arrival within a draw. Through services carry that
progress and the previous arrival through closed terminals without
creating a chain of itinerary legs. The final fare cap applies to
the amount paid, including any unspent transfer credit.

Workers share the [selected timetable](crates/kernel/src/transit/mcraptor/timetable.rs)
and the service masks for one query. For `n` active scheduled
trips at `s` positions, store eight bytes per active trip for
its source index and first position with nondecreasing remaining
arrivals. For `n > 0` add `4 × s × floor((n − 1) / 4)` bytes of
departure bounds. These counts exclude table headers and flags
for repeated stops. A pattern with no active trips needs neither
trip records nor bounds.

A frequency template keeps
its original trip index and a lower bound for its first possible
alighting, eight bytes in total. A decreasing suffix or a clock
that could wrap disables the bound. Boarding still checks the
period and the offset at the actual stop.

Each [worker](crates/kernel/src/transit/matrix.rs) owns an index
of four bytes per stop. Only reached stops get [two fare lists](crates/kernel/src/transit/mcraptor/bags.rs).
Slots follow first insertion order within one draw. Either list
can grow to hold all incomparable states. Before the next draw,
clear the index and previous-round ranges for the reached stops.
Keep space for up to two entries per list and release larger
allocations. A slot can then serve a different stop or origin.
No other worker reads the slot. The pool ends with its matrix call.

The [scheduled scan](crates/kernel/src/transit/mcraptor/scheduled/offers.rs)
compares fares only for riders who cannot board again at a later
visit to their stop. It uses a private four-byte index per active
trip in the largest pattern it has seen. A row is created on
the first such boarding. Store its fare in the row and allocate
a list only for additional incomparable fares. No list is cut
short during a scan. When changing patterns, clear these lists
and release those with room for more than four extra fares.
A reused row must belong to this scan and match the trip rank.
Storage counts exclude unused vector capacity.

A fare search reuses its [round buffers](crates/kernel/src/transit/mcraptor.rs)
for all draws from one origin. It reads marked patterns in
ascending order. Before walking between stops, copy the marks
of stops reached on board. A newly reached stop can contribute
to the next boarding round but cannot start a second walk in
the current one.

After the last permitted boarding, only the alighting list
contributes to the result. A transfer walk can change only the
list for a future boarding. Skip those walks if even the largest
representable transfer cost at the requested speed fits after
the latest allowed arrival. Otherwise run the original checks so
a clock overflow still reports a [chronology error](crates/kernel/src/transit/mcraptor/tests.rs).
The final walk to each destination is computed separately.

On a [frequency pattern](crates/kernel/src/transit/mcraptor/frequency.rs)
the fare search keeps the original draw slot for every period,
including periods on inactive trips. Each boarding uses the first
eligible departure across all periods of its own template. One
template can overtake another. On a loop, boarding again leaves
the earlier rider on board.

For one template a rider's shift adds the same number of seconds
to each remaining arrival. Suppose a retained rider has a smaller
or equal shift and a fare that dominates the next boarding,
including transfer credit and expiry. At every later open stop
the retained rider offers an arrival no later than the new rider.
It reaches both fare lists first. When fare comparisons are
transitive, the later offer cannot change either list. Keeping
one earlier offer per eligible template bounds the comparison
cost. Missing a possible match only leaves extra work.

Use this rule only when the shifted clocks cannot wrap, the
remaining arrivals are nondecreasing and the first one respects
the prior state's clock. Otherwise check the rider at each open
stop, preserving any chronology error. Fare dominance also needs
[exact arithmetic](crates/kernel/src/fares/mod.rs) for the ride
limit. The [vehicle enumeration](crates/kernel/src/transit/mcraptor/frequency/tests.rs)
checks both lists and the order of the accepted states.

By default a sampled transit matrix uses an independent one-minute window, one
seeded draw and P50 for each requested second. Explicit sampling requests
can widen each window and report up to five distinct percentiles. Missing pairs remain explicit. Rounded matrix minutes are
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

[Transfer rules](crates/kernel/src/transit/rules.rs) rebuild a byte of
selector flags per indexed stop when loading a graph. Flags include
parent stations. If neither prior alighting stop has any outgoing rule,
the current clock, boarding margin and ordinary criteria suffice to
compare two walks at the same stop. Otherwise the search retains the
previous stop, alighting time and required route or vehicle identity.
A rule on a departure trip still forces an individual check of that
vehicle. A stop or route minimum can be checked once for the whole
pattern at that boarding position.

The [readiness check](crates/kernel/src/options/search.rs) tracks the
last forbidden second. The walk clock includes the passenger margin.
Under [`after_minimum`](docs/protocol.md#calendars-and-transfer-rules)
the minimum measured from the preceding vehicle also includes that
margin. Use the later bound. Both choices can only tighten the reverse
search's optimistic limits. Reading the same vehicle and walk times in
a different request needs no cache invalidation.

[Conversion](src/journey.rs) checks the sum of legs and waits and preserves
feed-scoped stop, route and trip IDs. [Shape checks](src/shapes.rs)
trim a full access edge at the network's own snap when it lies on the
reported geometry. They keep unverified off-street connectors separate.
A line that cannot be reconciled with an endpoint can be withheld without
changing any clock. Geometry is insufficient evidence of accessibility.

## Parallel jobs

The [scoped worker helper](crates/kernel/src/sys.rs) counts the calling
thread as one worker. For a batch of *n* jobs it launches at most *n − 1*
additional threads, runs the first job on the caller and collects results
in input order. The scope joins outstanding jobs even on a panic.
Targets without thread support run the jobs sequentially.

Jobs must be independent. A failed thread start drops the closure
that would have run the work. Keep each pending input in its own
slot outside that closure until the worker claims it. The lock on
the slot lasts only for the move. On the first refusal, stop starting
threads for the batch. Run the first job, join the started workers,
then run the remaining jobs on the caller. A panic still unwinds.
[Failure tests](crates/kernel/src/sys/tests.rs) check every refusal
position, borrowed inputs and propagation of a worker panic.

The [engine budget](src/parallelism.rs) counts spare workers across
concurrent analytical and journey queries. The caller always runs one
job. Divide the free extras by the number of callers still without
a reservation, round up, then grant at most the requested extras.
For ten routing threads and four callers asking for eight threads each,
the grants including callers are 3, 3, 2 and 2. A smaller request
leaves more capacity for the next one.

The lock protects only two counters, free extras and active reservations.
It is released before routing or writing rows. The reservation lives
with the prepared query, including its row callbacks. It returns
the workers on success, error or unwind. A facility solver starts a
new reservation after its cost matrix finishes. Realtime views inherit
the counter so an update cannot double capacity. Independent engines
can [join the same budget](docs/installation.md#share-capacity-across-networks).
The host limits the sum of active callers across them. No request
waits for a spare worker or changes its sampling plan to fit. See the
[concurrency tests](tests/support/parallelism.rs).

## Integration boundary

The public stream returns bounded alternatives. Configurable fare
analysis and network scenarios use the [native API](docs/advanced.md).
[GTFS Realtime](docs/realtime.md) uses local files. A validated set of
snapshots produces a new timetable view. Unmodified patterns, streets and
transfer distances are shared. Changed trips keep their original vehicle
on other dates and get a separate pattern on the requested date. This
preserves the ordering assumptions when a delayed vehicle is overtaken.
Updates start from the original graph and a request pins its chosen view.
The service locks only the reference swap. A reader can temporarily keep
an older view alive. Budget for overlap during replacement.

[Service time](src/clock.rs) has one origin for clock conversions,
predictions and adjacent dates. Resolve local noon once per date and
subtract 43,200 seconds on the UTC axis. Parsing a local label requires
a unique instant. A batch reuses the time zone and origin, keeps one
zoned instant per result and formats the timestamps during serialization.
It never requests or replaces a calendar window.

[Adjacent dates](src/calendar.rs) use a single cached
[calendar window](crates/kernel/src/transit/window.rs) per graph revision.
It shares the streets, walking distances and original timetable. It adds
active trips from nearby dates on one elapsed axis, using the difference
between GTFS day origins. Trip inspection always uses the source date.
Ordinary single-date queries bypass the cache. An adjacent-day lookup
uses the anchor date and the upper bound in elapsed seconds. Round the
horizon up to four hours, with a minimum of 28 hours. The same date can
satisfy a shorter request. A new anchor or a longer horizon replaces
the one cached window only after preparation succeeds.

Only one caller builds a replacement per revision. It works outside
the lock. [Readers](tests/support/calendar.rs) can still acquire the
published window or finish with a pinned copy. A miss waits on a
condition variable and checks its own cancellation token every five
milliseconds while waiting. The builder checks between batches of trips.
A failure, observed cancellation or panic releases the reservation.
Drop a displaced timetable outside the lock. Long extended windows and
overlapping requests on different dates can keep several timetables
alive. Save the original graph and reconstruct the view on demand.

[Frequency templates](crates/kernel/src/transit/layer.rs) have zero
offset at the first departure. Waiting at the first stop can put its
arrival before zero. [Graph loading](crates/kernel/src/transit/saved.rs)
recognizes older format-7 templates with the first arrival at zero
and shifts their offsets once without changing the frequency periods
or trip indices.

A frequency template that is inactive on the anchor date gives its draw
slot to the first projected vehicle using that template. Further dates
draw independently. Original slot order stays stable across horizons and
workers. Tests use an independently written single-date equivalent for
the same two-day service.

The [linked trip index](crates/kernel/src/transit/links.rs) resolves
feed-scoped terminals against active vehicles on each calendar view.
It stores only direct edges. A deadline search can initialize one
reverse permutation of those edges per active service index. The
cache budget counts one machine word per edge even before the first
use. No path list is stored. The three searches scan every eligible
first boarding of a linked trip, including later vehicles on FIFO
patterns. Branches propagate within the same round and each downstream
vehicle is visited at most once per boarding. Detailed searches add
reverse edges to their lower bounds and retain intermediate calls for
path reconstruction only. Time-only matrices need no path history.
[Tests](tests/linked.rs) compare fare frontiers, sampled and detailed
times before and after a missed connection.

Unsupported areas include automatic feed downloads and multi-zone routing. There is no automatic routing
fallback. Compare complete days offline before switching an application.
Key caches by the exact engine, graph revision, feed order, service clock
and all query options. Switch an entire revision together and retain a
known-good graph for rollback. Keep consumer-specific code in its own
repository.
