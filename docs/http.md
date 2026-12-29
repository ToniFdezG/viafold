# Local HTTP API

Use `viafold serve` to share a loaded graph across programs running on
one trusted computer. It uses the same queries and response records as the
[stream protocol](protocol.md). This API has no authentication. Use
`stream` when you only need one client or want to avoid a listening port.

Requests cannot create or read files. For direct Parquet and CSV writes
use the [local exporter](export.md).

## Start a server

```sh
viafold serve demo.viafold --port 8787 --workers 1 --query-timeout-s 60
```

The server reads the graph once, binds to IPv4 loopback and writes its
listening URL to standard error. Use `--port 0` to let the OS choose an
available port. The default is 8787. Stop the process with Ctrl-C.
A graph update requires a restart. In-flight work is lost on shutdown.

## Live schedules

Use [local GTFS Realtime files](realtime.md) with `--updates` and an
optional `--refresh-s` period. HTTP can inspect `snapshots` in the
inventory and query `alerts`. Only the operator can load replacements.
When an enforced maximum age expires, queries and inventory return 503
until a current batch succeeds. Health checks still report process liveness.

## Send one query

With the [transfer fixture](../examples/transfer.ndjson) and a second
terminal in the repository root, try

```sh
curl -fsS http://127.0.0.1:8787/healthz
curl -fsS http://127.0.0.1:8787/v1/info
head -n 1 examples/transfer.ndjson | curl -fsS -N \
  -H 'Content-Type: application/json' --data-binary @- \
  http://127.0.0.1:8787/v1/query
```

| Method and path | Success body | Media type |
| --- | --- | --- |
| `GET /healthz` | `{"status":"ok"}` when listening, including during saturation | `application/json` |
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

- A non-2xx response indicates a transport or decoding error. The client
  may inspect the `error` field when present. A malformed message or
  unknown field returns 400. A disallowed host, origin or query string
  returns 403. The body read deadline is 10 seconds (408). A request
  above 1 MiB or an unreadable body returns 413. Send uncompressed
  `application/json` (415 for other formats).
- A full worker pool returns 503 immediately. Retry with bounded backoff.
  Limit the total work in your application.
- After decoding, the response can already have started. The HTTP status
  is 200 even if validation or routing produces an error record. Inspect
  the records before accepting the result. A connection failure can
  prevent delivery of that record.

## Capacity and privacy

Set `--workers` from 1 to 8. The default admits one query at a time,
including its body read. Each active query has separate scratch space.
A matrix can use up to `limits.threads` routing threads within a worker.
Use one thread per request to start. Measure peak memory and CPU before
increasing either setting.

The adapter buffers one 16 KiB block plus a queue of up to four blocks
per producer, in addition to the graph, request, query results and
transport buffers. Dropping the HTTP response signals its producer even
before the first write. A queue blocked for 30 seconds fails the write.
The slot stays reserved until the producer exits. Only health checks
bypass the query slots.

Use `--query-timeout-s` to bound routing work per request. Supply 1 to
86,400 seconds. By default searches have no server time limit. The timer
starts after the body is decoded and the graph is selected. It covers
`route`, `plan`, `journey_window`, `via`, `matrix`, `journey_matrix`, `journey_durations`, `accessibility`,
`facilities`, `catchment`, `supply`, `fleet`, `assign`, `assign_frequency` and `reach`.
This is separate from the passenger's travel time budget.
A cancelled query returns an error record if the connection still
accepts data. Discard all rows from that query.

On a network with timed station paths, a new walking speed can require
a [transfer table](../ARCHITECTURE.md#stations-with-fixed-traversal-times).
A client can cancel while waiting for that table or between stop searches.
The service continues to answer requests for the previous speed while
computing the new one. The service never publishes a partial table.

Cancellation is cooperative. A setup step such as preparing the service
calendar or building an index can finish before the next check. A long
geometry operation or a blocked write can outlast the timer. A consumer
should also set a connection timeout.

Use a literal `127.0.0.1:PORT` or `localhost:PORT` Host header. Browser
Origin headers and URL query strings are rejected. There is no CORS,
TLS, authentication or tenant isolation. Never forward the port to an
untrusted network. Keep coordinates in the request body and out of logs.
Review the [operating boundary](../SECURITY.md) before deployment.

For an embedded build without HTTP dependencies use
`cargo build --locked --release --no-default-features`.
