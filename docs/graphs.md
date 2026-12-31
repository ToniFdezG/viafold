# Serve independent graphs

Use one local HTTP process for independent networks on a trusted host.
Choose a graph for each request. A connection can change graphs between
requests. The same saved file supports routes and analysis. Calendars,
time zones, timetable updates and routing caches belong to the selected
graph. There are no transfers between IDs. A single connected graph
still requires one agency time zone.

For one fixed graph keep using [the original command](http.md#start-a-server).
In both modes only trusted loopback clients should have access. All
clients can use every configured graph. An ID is a selector, never a
credential. Use separate processes and OS permissions for different
trust domains.

## Start with two networks

For the same example with a private gateway and persistent volume,
see [two graphs in Compose](docker.md#select-one-of-two-graphs).

From the repository root, build two small networks with different
clocks. The example uses the same feed key on purpose. It requires a
[CLI with HTTP support](installation.md).

```sh
D=$(mktemp -d)
mkdir "$D/first" "$D/second"
cp tests/fixtures/grid.osm.pbf "$D/first/"
cp tests/fixtures/grid.osm.pbf "$D/second/"
cp tests/fixtures/weekday.zip "$D/first/shared.zip"
cp tests/fixtures/mixed_clock.zip "$D/second/shared.zip"
viafold build "$D/first" "$D/first.viafold"
viafold build "$D/second" "$D/second.viafold"
cat > "$D/graphs.json" <<'JSON'
{
  "memory_bytes": 134217728,
  "graphs": [
    {
      "id": "early", "file": "first.viafold",
      "resident_bytes": 12582912, "load_bytes": 4194304,
      "query_bytes": 8388608
    },
    {
      "id": "late", "file": "second.viafold",
      "resident_bytes": 12582912, "load_bytes": 4194304,
      "query_bytes": 8388608
    }
  ]
}
JSON
viafold serve --graphs "$D/graphs.json" --workers 4 --routing-threads 6 \
  --max-connections 32 --queue-timeout-ms 100 --query-timeout-s 30 \
  --refresh-s 15
```

In a second terminal ask for the same service clock on each network.

```sh
for graph in early late
do
  curl -fsS -H "Viafold-Graph: $graph" -H 'Content-Type: application/json' \
    --data '{"op":"clock","date":20260715,"times":[{"at_s":28800}]}' \
    http://127.0.0.1:8787/v1/query
done
```

The first answer gives 12:00 UTC for 08:00 local time. The second
gives 23:00 UTC on the **previous day**. Check `agency_timezone` and
the full date in each [clock record](protocol.md#convert-a-service-clock).
Use the same header with any [query](http.md#send-one-query).
Press Ctrl-C in the first terminal to [drain the service](http.md#stop-a-server).

From Python, [select an ID on a shared pool](python.md#select-independent-graphs).
The same manifest works with `viafold.serve_graphs`.

## Select a graph

Send exactly one `Viafold-Graph` header for inventory or computation.
Use 1 to 64 ASCII letters, digits, hyphens or underscores. IDs are
case-sensitive. Keep private details out of them. The service has
no catalogue of configured names for clients to fetch.

| Request | Without an ID | With a configured ID |
| --- | --- | --- |
| `GET /healthz` | Check the event loop | Same process check, ignores ID |
| `GET /readyz` | Check the configured directory | 200 for a resident, current view, 503 if cold, expired or publishing |
| `GET /v1/info` | 400 | Load if needed, then return the inventory |
| `POST /v1/query` | 400 | Read one JSON request and stream the usual records |

Readiness never loads a graph or moves it up the eviction order. Use
inventory to warm a particular graph. Global readiness says nothing
about any file. Repeated, malformed and empty selectors return 400 on
the three endpoints that inspect them. An unknown ID returns 404.
A server started with one fixed graph rejects selectors on those
endpoints with 400. A failed selection closes the connection before
reading a POST body.

The usual [HTTP failures](http.md#handle-failures) still apply.
`503` with `graph capacity unavailable` means there was insufficient
memory to admit a request or load. `snapshot unavailable` means the
requested graph or a configured input was unavailable, invalid, too
large or expired. A slot refusal is reported separately. Check the
status and the final record. An unavailable graph cannot produce a
valid unreachable answer. For a failed cold load, the development
server can include a [graph error code](installation.md#recover-from-a-failed-request).
Readers waiting for the same load receive the same failure.
Replace the file atomically and issue a new request. An unsuccessful
refresh leaves the prior graph available under its original
freshness rules.

## Size the shared budget

Use private, local, regular files. Paths can be absolute or relative
to the manifest. The server reads this UTF-8 JSON file once at startup.
Its size limit is 1 MiB. Configure 1 to 1,024 unique IDs. Unknown fields,
duplicate IDs, nonpositive reservations and a budget too small for one
cold query on any configured graph are errors. Restart to change the
directory, paths or reservations.

Choose the following reservations in **bytes** from measurements with
your data and maximum allowed requests. The example sizes apply only
to the synthetic files.

| Field | Allow for |
| --- | --- |
| `memory_bytes` | Combined allowance for application buffers, active calls and retained graphs |
| `resident_bytes` | One loaded revision, including the static base, active updates, decoded tables and warm caches. The saved file must fit this size. |
| `load_bytes` | Additional temporary space during decoding and update checks. Each update file must fit this size. |
| `query_bytes` | Scratch space held by each active search on that graph, including parallel workers |

Deduct two 1 MiB upload buffers and two 16 KiB output chunks per worker,
plus four 16 KiB queued chunks per accepted connection slot. The example
reserves 10.125 MiB for these buffers. The first call on a cold ID needs
another 24 MiB. Concurrent requests for that graph share one load. Each
needs 8 MiB of query allowance. After the load, 4 MiB returns to the
pool. Both active and previous revisions count during replacement.
A request keeps its revision until the server finishes producing its
response. A disconnected reader cancels routing. A shared file read can
still finish and warm the cache.

If the request cannot fit, release idle graphs in order of least recent
admitted use. Skip active readers and pending loads. If even all eligible
graphs together cannot cover the request, refuse it before evicting any.
During eviction, other requests can still use any free bytes the
incoming request does not need. The retiring graphs stay charged until
their memory is released. The next access to an evicted ID reads the
current files. A bad input can fail that cold load.

**This accounting bounds reservations.** It does not measure allocator
usage or cap process RSS. Understating decoded data, temporary storage,
caches or search scratch can exhaust memory. Leave headroom for the
runtime, manifest, decoded requests, socket buffers, stacks and allocator
retention. Enforce [process limits](../SECURITY.md#operating-boundary).
[Measure peak RSS, CPU and latency](measurements.md#concurrent-requests-across-networks)
through loading, simultaneous reads, replacement and recovery before
raising concurrency.

The [worker count and routing thread budget](http.md#capacity-and-privacy)
apply to all IDs together. A cold load runs on an admitted worker.
Waiting for that same load also occupies an admitted worker. A burst on
one ID can delay another. There is no per-ID fairness guarantee. Queue
and upload limits apply before graph access. The query timeout starts
after selection and loading. Budget for these steps at the caller.

[Compare three deployments](measurements/independent-graphs.md) before
choosing a layout. In the three-graph test, the shared process reduced
the total warm wall time but used more CPU and increased p95 latency
on two of the three graphs.

## Limit requests per graph

By default every ID can use the full worker pool and queue. To prevent
one ID from taking every slot, add `admission` to its manifest entry.
With the four workers and four waiting places from the first example,
replace the entry for `early` with

```json
{
  "id": "early", "file": "first.viafold",
  "resident_bytes": 12582912, "load_bytes": 4194304,
  "query_bytes": 8388608,
  "admission": {"workers": 2, "max_queued": 3}
}
```

Restart the server. At most two calls can work on `early` and three
more can wait. A sixth receives `503` even if other workers are idle.
Without its own limit, `late` can still use all four workers when
`early` is idle. Both IDs keep the same limits across reloads.

- Set `workers` from 1 through the server worker count. This covers
  inventory, uploads, loading or joining a load, routing and response
  production. A refresh also needs a slot.
- Set `max_queued` from 0 through the server's waiting capacity.
  Zero means refuse immediately if either limit blocks the call.
  Use zero when the [server queue](http.md#absorb-a-short-burst)
  is disabled. A waiting call counts against both queues.
- Give both fields as integers. Omit the entire object to inherit
  the server policy. Null, missing fields and excess limits fail
  startup.

The server assigns both active slots together. The oldest waiting
caller whose ID has room gets the next worker. For example, while two
calls run on `early`, a later call on `late` can start. When one of the
two finishes, the first waiter on `early` keeps its original priority.

A caller has one deadline, **100 ms** in the example. The application
reads the body only after admission. A refusal at either limit returns
the same [busy response](http.md#handle-failures). Health and readiness
probes still need a connection but bypass both limits.

Limits reserve no capacity for other IDs. They cannot divide the CPU,
routing threads, memory or socket pool. A busy ID may still delay
others, and a quiet server can leave workers idle.
[Measure a mix of graphs and one active graph](measurements/graph-admission.md)
before setting a limit. Check the share of requests that meet the
deadline on **each** ID. A higher total can hide a regression on
one graph.

## Replace a graph or update a timetable

Publish immutable files by atomic replacement in a private directory.
With `--refresh-s`, one background pass checks resident graphs after
each interval. The pass skips IDs at their own limit, releases the
worker between graphs and stops at the first ID that cannot get a
shared worker. The next pass resumes there. Continuous saturation can
delay a refresh. The [dispatcher](../ARCHITECTURE.md#dispatch-admitted-requests)
gives admitted queries priority over a pending refresh. If a
worker cannot start, the current graph remains available under its
existing age policy. The next interval can try again.
Without the option a resident graph retains its files
until eviction or restart. Replacing a file does not change the path
configured in the manifest.

For [GTFS Realtime](realtime.md#operate-a-local-service), add an
`updates` array to that graph's entry. Each object has a `feed` key,
an integer `date` in YYYYMMDD form and a `file` path. Allow at most
32 distinct feed and date pairs per graph. For example, on a graph
with the matching feed and date, use

```json
{
  "id": "live", "file": "service.viafold",
  "resident_bytes": 33554432, "load_bytes": 16777216,
  "query_bytes": 8388608,
  "updates": [{"feed":"shared","date":20260715,"file":"latest.pb"}],
  "max_age_s": 90
}
```

The optional `max_age_s` applies to every snapshot on the graph.
Use it only with current data. Omit it for archived examples. The
single-graph flags `--updates` and `--max-age-s` are unavailable with
`--graphs`. Keep static and live inputs compatible throughout each
rollout. Separate file renames are independent operations.

On a changed graph header the worker [validates the open revision](installation.md#pin-an-open-graph).
If only update bytes change it reuses the static base. The new view
is published only after the entire set loads successfully. A failed
replacement leaves the previous resident view available while its
timestamps remain current. The worker remembers configured update
timestamps across eviction to reject older batches until restart.
A previous reader can outlive publication. Reserve room for the old
and new views plus load space at the same time.

[Run the loopback check](../scripts/check_graphs.py) to compare
three independent services with the shared process and stream CLI.
It reuses a feed name across networks and changes both static and
realtime files while the process is running.
