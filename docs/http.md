# Local HTTP API

Use `viafold serve` to share one loaded graph or
[several independent graphs](graphs.md) across programs on a trusted
computer. It uses the same queries and response records as the
[stream protocol](protocol.md). This API has no authentication. Use
`stream` when you only need one client or want to avoid a listening port.
For separate containers on a trusted host, the [private Compose example](docker.md#serve-on-a-private-compose-network)
authenticates clients at a gateway and keeps Viafold on loopback.

From Python, [open a pool of local connections](python.md#connect-to-a-running-service)
with `viafold.HttpNetwork`. To manage the server process in the same
script use [`viafold.serve`](python.md#share-one-graph-across-threads).
For [several IDs](python.md#select-independent-graphs), use `HttpGraphs`
or `serve_graphs` to share a pool across graphs.

Requests cannot supply file paths or write files. Only the operator
configures the graph and update files. For direct Parquet and CSV
writes use the [local exporter](export.md).

## Start a server

```sh
viafold serve demo.viafold --port 8787 --workers 1 --query-timeout-s 60
```

The server reads the graph once, binds to IPv4 loopback and writes its
listening URL to standard error. Use `--port 0` to let the OS choose an
available port. The default is 8787. Stop the process with Ctrl-C.
In this mode changing the base graph requires a restart. [Let active
requests finish](#stop-a-server) while routing new work to another process.

For lazy loading and atomic graph replacement, [start with a manifest](graphs.md#start-with-two-networks).
Use `Viafold-Graph` on each query and inventory request in that mode.
The fixed graph command accepts requests without a selector.

## Stop a server

To replace the graph, build and test the next file separately, start a
second server on another port and check [readiness](#check-readiness).
Move callers to it before stopping the old process. Account for both
graphs in the memory budget during this overlap.

Send SIGTERM or SIGINT on Unix, or use Ctrl-C or Ctrl-Break in a
Windows console. The server stops accepting connections, stops
scheduling refreshes and closes idle sockets. It can finish the
current request on each connection. This includes an upload whose
headers were received and a request waiting for a worker. The usual
queue, body, routing and socket timeouts still apply. Start a fresh
connection to the new server for subsequent work.

```sh
viafold serve demo.viafold --workers 4 --query-timeout-s 20 --shutdown-timeout-s 30
```

The shutdown deadline covers all connections together, including
the final response writes. Set 1 to 86,400 seconds. The default is
30 seconds. If time runs out the process exits unsuccessfully and
reports `HTTP shutdown deadline reached`. A forceful stop can also
interrupt a response. Discard incomplete records and any stream
missing its terminal count. A successful process exit does not
guarantee delivery to a disconnected client.
[Check shutdown under load](measurements/concurrent-routing.md#verify-shutdown-with-pending-uploads)
with the synthetic matrix.

## Live schedules

Use [local GTFS Realtime files](realtime.md) with `--updates` and an
optional `--refresh-s` period. HTTP can inspect `snapshots` in the
inventory and query `alerts`. Only the operator can load replacements.
When an enforced maximum age expires, queries and inventory return 503
until a current batch succeeds.

### Check readiness

Use `GET /healthz` to check the event loop. Use `GET /readyz` to check
whether the graph is available under the configured snapshot age policy.
A successful probe returns 200. If a batch is being published or the
current view fails that policy, readiness returns 503 with
`{"status":"unavailable"}`. The process can still be healthy. A failed
refresh leaves the previous view ready while that view is current.

With `--graphs`, the unqualified readiness probe checks only the
directory. [Supply an ID](graphs.md#select-a-graph) to check one
resident graph. This never triggers a load.

Both probes skip the query queue and respect [connection limits](#limit-connections).
Neither reserves a worker. A ready server can still be busy when the
next query arrives. Check the [inventory](realtime.md) separately for
details of the active batch.

## Send one query

With the [transfer fixture](../examples/transfer.ndjson) and a second
terminal in the repository root, try

```sh
curl -fsS http://127.0.0.1:8787/healthz
curl -fsS http://127.0.0.1:8787/readyz
curl -fsS http://127.0.0.1:8787/v1/info
head -n 1 examples/transfer.ndjson | curl -fsS -N \
  -H 'Content-Type: application/json' --data-binary @- \
  http://127.0.0.1:8787/v1/query
```

| Method and path | Success body | Media type |
| --- | --- | --- |
| `GET /healthz` | `{"status":"ok"}` on an accepted connection, even when workers are busy | `application/json` |
| `GET /readyz` | `{"status":"ready"}` when the graph passes the current age policy | `application/json` |
| `GET /v1/info` | The inventory record, equivalent to `{"op":"info"}` | `application/json` |
| `POST /v1/query` | One or more newline-delimited records for one JSON request | `application/x-ndjson` |

[Stop and line queries](catalogue.md) return one record per page.
Send the returned `next` object as `after` with the same filters. An
HTTP reload can change the snapshot between pages. Restart on a change.

For a matrix the example returns two rows followed by `{"type":"end","rows":2}`.
For a [journey matrix](protocol.md#journey-matrix) expect one `journey_row`
per origin and clock, followed by the same `end` record.
[`journey_durations`](protocol.md#duration-only) returns `duration_row`
with nullable seconds and separate estimate indices in the same order.
[Service and fleet studies](protocol.md#service-and-fleet) use
`supply_row` and `fleet_row` respectively. The count includes any
exclusion notice and individual runs.
[Passenger assignment](protocol.md#passenger-assignment) streams
`assignment_row`. The last row before `end` is the demand summary.
Set `capacity` to include [vehicle occupancy](assignment.md#check-vehicle-occupancy)
in the same response. [Frequency assignment](protocol.md#frequency-assignment)
uses the same frames. It pools runs and omits vehicle clocks.
Count the rows as they arrive. Reject the entire result if the response
is truncated, the count differs or a record has `type: "error"`. Single
queries such as `route` have one record. A valid null candidate means
the search found no journey under the supplied limits.

## Handle failures

In the development build, look for the optional `Viafold-Error`
and `Viafold-Recovery` headers on malformed queries (400), body
read or size failures (413) and failures to open a configured graph
(503). They carry a [stable code and a recovery step](installation.md#recover-from-a-failed-request).
A graph error never identifies a path or repeats the graph producer's
text. An invalid selector, unknown ID, capacity refusal or failed
snapshot update can have the same status as another problem.
Do not infer a graph error from status alone.

- For a failed HTTP request, check the status code first. The client
  may inspect the `error` field when present. A malformed message or
  unknown field returns 400. A disallowed host, origin or query string
  returns 403. The server must finish reading the body before 10 seconds
  elapse, including the wait to resume a delayed read. A timeout returns
  408. A body above 1 MiB or an unreadable body returns 413. Send
  uncompressed `application/json` (415 for other formats).
- When no worker or [waiting slot](#absorb-a-short-burst) is available,
  the server returns 503 with `{"error":"all query slots busy"}`.
  Only retry that refusal with a bounded delay and a finite attempt
  count. A stale snapshot also returns 503 and requires a fresh update.
  The server can reject an upload before reading the body. It signals
  `Connection: close` for busy, unsupported, oversized and timed-out
  uploads. Start a fresh connection for the next request. If the upload
  itself fails, do not assume the server rejected it before execution.
  For large requests [wait for permission](python.md#wait-before-uploading-a-large-request)
  with `Expect: 100-continue`. Viafold sends permission only when
  it starts reading the admitted request body. An error after that
  point cannot be used as evidence of refusal.
- If an admitted request needs a new worker and that thread cannot
  start, the server releases the permit and returns 503 with
  `{"error":"request worker unavailable"}`. This can happen after
  HTTP 100. Check the host's available resources before submitting
  more work. The [Python client](python.md#share-one-graph-across-threads)
  raises `WorkerUnavailableError` for that complete 503 reply.
  A worker that fails after starting but before sending a
  status returns 500 with the same body.
- After decoding, the response can already have started. The HTTP status
  is 200 even if validation or routing produces an error record. Inspect
  the records before accepting the result. A connection failure can
  prevent delivery of that record.

## Capacity and privacy

Set `--workers` from 1 to 8. The default admits one query at a time.
Admission covers the body read, decoding, graph selection, search and
output production. Each active query has separate scratch space.
The server checks for a free worker before buffering a request body.
In manifest mode the [graph reservation](graphs.md#size-the-shared-budget)
can still refuse the decoded request before opening a graph.
With the optional queue enabled, waiting requests hold no worker.
A worker decodes the JSON while the event loop continues serving
connections and health checks.

Set `--routing-threads` to cap the total number of threads available to
route admitted queries. Include the workers themselves. With four
workers the valid range is 4 through 32. For example, start with

```sh
viafold serve demo.viafold --workers 4 --routing-threads 6 --query-timeout-s 30
```

Four calls can run at once. Up to two extra threads are available for
parallel stages across those calls. Each request still has its own
`limits.threads` ceiling of 1 through 8, including its calling thread.
The default request uses one. A parallel request leaves capacity for
the remaining workers. In this example the first two parallel calls
can use two threads each. Further calls use their own workers until
a reservation ends. This also limits a lone request on an idle server.
An active request never waits for a spare thread. If the system
refuses an extra [routing thread](../ARCHITECTURE.md#parallel-jobs),
the existing worker finishes the unstarted work. Its deadline
still applies. This fallback covers parallel routing inside an
admitted call. The [HTTP workers](../ARCHITECTURE.md#dispatch-admitted-requests)
start as needed and retire after ten idle seconds. Refusal to start
one of those workers is a [service error](#handle-failures).
Current and previous realtime views [share the same budget](installation.md#share-routing-threads).

If omitted, the total uses the parallelism available to the process,
clamped between `workers` and `8 × workers`. If detection fails, each
worker runs on its own. The count excludes the event loop. In fixed
graph mode it also excludes startup and realtime refresh. With
`--graphs`, cold loads and refreshes share the worker limit across
all networks. Use a separate [connection limit](#limit-connections).
Measure CPU, resident memory and tail latency using representative
requests before increasing concurrency.

### Limit connections

An idle client can occupy a socket without running a query. Use
`--max-connections` to limit the number of accepted TCP connections
across all endpoints. The default is 128. Choose 1 to 65,535 and
allow room for idle client pools and health checks. Keep the sum of
this limit, the listener and any other open files within the process
file descriptor budget.

```sh
viafold serve demo.viafold --workers 4 --max-connections 32 --connection-timeout-s 15
```

Here, up to 32 connections can use the server and four queries can run
at a time. Further clients wait in the operating system's listen queue
while capacity is full. They can time out or fail to connect without
an HTTP status. The [worker queue](#absorb-a-short-burst) starts only
once a query reaches the router. A health probe bypasses the workers
but still needs a connection.

`--connection-timeout-s` sets two separate deadlines in seconds.
The default is 120. Choose 1 to 86,400.

- Send a complete request header within that time. The clock starts
  when the server starts reading a request, including the idle wait
  for the next header on an existing connection. Partial headers
  do not restart the clock.
- A blocked socket write must make progress within that time. A
  successful write starts a new allowance for a later stall. Once
  a stall reaches its deadline, the server closes the socket even
  if the next attempt could have written more bytes.

Either timeout can close the socket without a final record. Neither
sets a time limit on computation. Budget for [body upload](#handle-failures),
[output buffering and search](#bound-output-and-query-time) separately.
The limits bound simultaneous activity. They do not guarantee a
maximum request duration or a process memory ceiling.

### Send small responses on reused connections

A client that reads many small streamed results can spend most of
its time waiting for the last bytes. With a build after 0.1.0, try

```sh
viafold serve demo.viafold --workers 2 --tcp-nodelay on
```

This asks the OS to send short writes promptly on each accepted
socket. It applies to both single graphs and manifests. If the
socket rejects the hint, the server continues with its normal TCP
settings. Omit the option or use `--tcp-nodelay off` to retain the
system default. Other values and repeated options fail at startup.

Keep the same graph, clients and request order when comparing the
settings. Check CPU use, peak memory, p95 and complete response
bodies. The [Linux container measurements](measurements/container-http.md)
show why a lower median on one network can coexist with higher
costs elsewhere.

### Absorb a short burst

By default a request arriving with all slots occupied receives 503.
To wait for one of the active workers, set `--queue-timeout-ms` from 1
to 10,000 milliseconds. For example, with four active slots, allow up
to four more callers to wait for as long as one second.

```sh
viafold serve demo.viafold --workers 4 --routing-threads 6 --queue-timeout-ms 1000
```

By default an enabled queue has one waiting place per worker.
Use `--max-queued` to change the total to 1 through 65,535. It
requires `--queue-timeout-ms`. For example, to allow up to 32
requests across eight active slots and 24 waiting places, run

```sh
viafold serve demo.viafold --workers 8 --routing-threads 8 --queue-timeout-ms 1000 --max-queued 24
```

Adding waiting places does not start more routing threads. Check
[connection capacity](#limit-connections) too. Every waiting request
occupies a connection, as do idle clients. Leave room for probes and
other users. See the [capacity comparison](measurements/http-admission.md)
for 16 to 64 clients. When callers can wait, a larger queue can reduce
repeated refusals at the expense of longer waits. With short client
deadlines, keep the queue small and bound demand before sending.
[Measure fixed arrivals](measurements.md#schedule-arrivals-at-a-fixed-rate)
against the fraction of demand that meets the caller deadline.
Count refused and unsent calls as missed demand. The
[fixed-rate test](measurements/http-rate.md#vary-both-waiting-time-and-queue-capacity)
shows how a longer queue can reduce the number of timely replies.
With the [packaged command](measurements/http-rate.md#short-runs),
the 24-place example above helped one workload and hurt another.
Check [consecutive misses per operation](measurements/http-recovery.md#vary-the-requests-to-the-packaged-command)
as well as the latency of completed calls.

The same limit covers `GET /v1/info` and `POST /v1/query` together.
A free worker goes to the oldest waiting caller that can start.
With [per-graph limits](graphs.md#limit-requests-per-graph), callers
at their ID's limit keep their place while other IDs can proceed.
Assignment immediately frees the waiting places, even if the caller
has yet to resume. Each waiter occupies one shared pending slot
and, if configured, one slot in its ID's queue. It holds no routing thread,
body buffer allocated by the application or graph revision. Transport
buffers can still hold incoming data. The body read deadline starts
at admission. The routing deadline starts after decoding and graph
selection. A realtime update during the wait can therefore affect
the answer.

A full queue or an expired wait returns the same busy response as an
immediate refusal. A waiting request must obtain a worker before its
deadline. If the event loop resumes at the deadline or later, the
request gives up the worker without reading the upload. The next
waiter retains its own deadline and its place in line. Health checks
always bypass both limits.

Keep both directions of the socket open through the response.
For a queued upload, the server watches for a disconnect without
consuming the body. If it sees the connection close before admission,
it releases the waiting places and attempts a 400 response with
`upload closed before admission`. If bytes are already waiting in
the socket, observing a close can take until admission or the queue
deadline. Use `Expect: 100-continue` and wait for permission to send
the body. [Check disconnects and partial uploads](../scripts/check_http.py).

The queue bounds a burst. Sustained excess demand still requires
limiting calls at the source. Budget separately for the queue,
upload, calculation and response in the client timeout.

### Bound output and query time

The producer uses a 16 KiB buffer and queues at most four 16 KiB blocks.
Allow for another block during a send, plus the graph, request, query
results and transport buffers. Dropping the HTTP response signals its
producer even before the first write. A full queue waits at most
30 seconds per write or the remaining query time, whichever is shorter.
The slot stays reserved until the producer exits. A stalled stream can
end without a terminal record. Only health checks bypass the query slots.

Use `--query-timeout-s` to bound routing work per request. Supply 1 to
86,400 seconds. By default searches have no server time limit. The timer
starts after the body is decoded and the graph is selected. It covers
`route`, `plan`, `journey_window`, `via`, `matrix`, `journey_matrix`, `journey_durations`, `accessibility`,
`facilities`, `catchment`, `supply`, `fleet`, `assign`, `assign_frequency` and `reach`.
This is separate from the passenger's travel time budget.
A cancelled query returns an error record if the connection still
accepts data. Discard all rows from that query.

During [timetable selection](../crates/kernel/src/transit/raptor/selection.rs)
a matrix can stop before routing the first origin. Workers check
when choosing active trips, building the frequency draw plan and
selecting a new departure window. Journeys and fleet reports also
check when matching [linked trips](protocol.md#staying-on-board).
A cancelled request cannot publish an incomplete service index.

The Rust matrix and passenger APIs also check during
[fare validation](../crates/kernel/src/fares/validate.rs),
conversion of transfer rows and preparation of price bounds.
A sparse table sort can finish before the next check.
The standalone validation helpers have no request token.

While routing a [fare matrix](../crates/kernel/src/transit/mcraptor.rs),
a worker can stop during a round. This includes long departure
lists, frequency periods and transfers. During a single boarding
the [period scan](../crates/kernel/src/transit/mcraptor/frequency.rs)
checks the token every 256 periods. A check interval counts
records. It gives no upper bound in milliseconds.

During walking access for a transit matrix, workers check the same
cancellation token while examining street edges, pricing the final
walk to destination points and collecting stop times. The
[walking search](../crates/kernel/src/street/walk/frontier.rs)
checks at intervals of 1,024 edges. An interrupted search cannot
populate a [reusable access row](../crates/kernel/src/transit/matrix/batch.rs).
This also applies to a server deadline. It does not impose a time
limit on a single edge, a graph load or a socket read.

A transit matrix checks for cancellation between destinations,
including direct walks. During a transit [surface](../crates/kernel/src/isochrone/mod.rs)
the worker also checks while initializing a tile, between stops
and grid rows, and before passing each cell to the reducer.
Cancellation during the last destination still invalidates the
row. Processing one destination or walking from one stop can
finish before the next check.

Several [reach](protocol.md#reach) requests can share the work
of linking a grid to a street layer. This requires the same grid
and street mode. Each reader keeps its own deadline. A waiter
can cancel without interrupting the builder. If the builder
stops, another reader can take over. When sizing the service,
[allow for active arrays](../ARCHITECTURE.md#walking-to-thousands-of-cells)
in addition to the cached bytes. [Compare one and eight readers](measurements/surface-rows.md#link-a-cold-grid-for-simultaneous-http-readers)
for the first grid and subsequent requests.

On a network with timed station paths, a new walking speed can require
a [transfer table](../ARCHITECTURE.md#stations-with-fixed-traversal-times).
A client can cancel while waiting for that table or between stop searches.
The service continues to answer requests for the previous speed while
computing the new one. The service never publishes a partial table.

For [overnight trips](protocol.md#overnight-trips) a client can cancel
while waiting for a replacement timetable or during trip projection.
Other clients can still use the current timetable.

Several clients requesting the same active services, interpolation and
walking policy can [share service index preparation](../crates/kernel/src/options/search/index/cache.rs).
A waiting client can leave independently. If the builder stops, a
remaining client can take over. Each query retains its own deadline.
Changing policies frequently may require multiple builds. Allow for
their temporary memory when choosing the worker count.

Cancellation is cooperative. Validation, copying a schedule, preparing
vehicle positions or building geometry can outlast the timer. Set a
client timeout too.

Use a literal `127.0.0.1:PORT` or `localhost:PORT` Host header. Browser
Origin headers and URL query strings are rejected. There is no CORS,
TLS, authentication or tenant isolation. Never forward the port to an
untrusted network. Keep coordinates in the request body and out of logs.
Review the [operating boundary](../SECURITY.md) before deployment.

For an embedded build without HTTP dependencies use
`cargo build --locked --release --no-default-features`.
