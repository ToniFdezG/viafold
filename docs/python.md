# Viafold for Python

[Install a wheel](installation.md) to use the typed `viafold` module.
Open the graph outside your loop and use a context manager. Choose
`Network` for a single stream, exports and manual snapshot refresh.
Choose [`serve` or `HttpNetwork`](#share-one-graph-across-threads) for
read-only queries from several threads. Use [one pool for several
graph IDs](#select-independent-graphs) with `serve_graphs` or `HttpGraphs`.

## Try a matrix offline

An installed wheel includes a synthetic OpenStreetMap grid and GTFS
timetable. Use them to compute multimodal travel times in Python
without downloading inputs. Run the [first matrix](../examples/first_matrix.py)
with the installed package or copy this code into a Python session.
To map both departures and vary the time allowed for a transfer,
[open the notebook](installation.md#open-the-notebook).

```python
import viafold as vf

day = 20260715
alpha = (-77.05, 38.900)
transfer = (-77.04, 38.905)
bravo = (-77.03, 38.910)
places = [transfer, bravo]
starts = [28500, 28800]
labels = ["07:55", "08:00"]
columns = "[Transfer, Bravo]"
limits: vf.Limits = {
    "walk_minutes": 5,
    "trip_minutes": 60,
    "rides": 2,
}

with vf.example_network() as net:
    rows = net.matrix(
        date=day,
        departures_s=starts,
        origins=[alpha],
        destinations=places,
        limits=limits,
    )
    print("Minutes to", columns)
    for at, row in zip(
        labels,
        rows,
        strict=True,
    ):
        print(at, row["minutes"])

    trip = net.route(
        date=day,
        at_s=starts[0],
        origin=alpha,
        destination=bravo,
        limits=limits,
    )
    if trip is not None:
        end = trip["arrival_s"]
        clock = net.clock(
            date=day,
            times=[
                {"at_s": end},
            ],
        )
        times = clock["times"]
        stamp = times[0]["local"]
        print("Arrival", stamp)
```

```text
Minutes to [Transfer, Bravo]
07:55 [15, 35]
08:00 [None, None]
Arrival 2026-07-15T08:30:01-04:00
```

The two columns stay in destination order. At 08:00 the first bus
has already left by the time the traveler can board. There is no
other path to either stop under these limits. Both values are
`None`. A 35-minute display at 07:55 still misses an 08:30
appointment by one second. [Follow the transfer and final walk](first-journey.md#compare-a-departure-with-a-deadline).

`example_network()` opens a temporary [`Network`](#methods).
Each context builds one graph, runs a local child and removes
the files on exit. Finish a query before starting the next.
It needs a writable temporary directory. Pass `binary=` to
choose a compatible executable. File or process errors can raise
`OSError`. A failed build or query raises `ViafoldError`.
Use [your own files](#first-query) for actual service.

## Checking feeds

Inspect one trusted GTFS Schedule ZIP before you compile the streets.

```python
import viafold

report = viafold.validate_gtfs("tests/fixtures/weekday.zip")
if report["high"]:
    raise ValueError(report["issues"])
print(report["population"])  # {"checked": 4, "flagged": 0, "uncovered": 0}
```

The included command checks stop positions offline. `flagged` is a
subset of `checked`. A position with no estimate is `uncovered`.
An older command passed via `binary=` may omit `population`.

A readable feed can have blocking issues. An unreadable archive raises
`ViafoldError`. See [report fields and limits](installation.md#check-one-feed-before-building).

## First query

Use the graph and `D` directory from [Your first network](installation.md#your-first-network).
Run the [complete example](../examples/transfer.py) against the installed package.

```sh
uv run --no-project --python 3.13 --with ./dist/*.whl python -I examples/transfer.py "$D/demo.viafold"
```

The example prints two rows and the latest feasible departure, arrival
and estimate flag. Unreachable times appear as JSON null in this output.

```text
[15, 35]
[null, null]
28738 30601 False
```

To build your own network in Python, place one PBF and the desired GTFS
archives in a trusted directory. Use a fresh output name.

```python
import viafold

warnings = viafold.build("input", "city.viafold")
with viafold.Network("city.viafold") as network:
    inventory = network.info()
    print(inventory["linked_stops"], inventory["transfer_rules"])
```

Pass `profile="step_free"` or `profile="wheelchair"` to `viafold.build`
to apply [access restrictions](stations.md#choose-a-profile) to the
entire graph. Use `pedestrian_boundaries=True` to include eligible
[outer rings](installation.md#walk-around-an-outdoor-pedestrian-area)
at build time. The default is `False`.

On the [station example](stations.md#reproduce-a-transfer),
ask for directions from an entrance to the departure platform.

```python
with viafold.Network("example.viafold") as network:
    path = network.station_path(
        feed="pathways", origin="N", destination="A", step_free=True
    )
    if path is not None:
        for step in path["steps"]:
            print(step["sign"], step["seconds"], step["time_source"])
```

Review build warnings before using a graph. They can identify your input
files. For detailed diagnostics on trusted inputs run the CLI locally.

## Share one graph across threads

Use `viafold.serve` on a trusted machine when several Python threads
need independent queries. The context manager starts one Rust process
and asks the OS for an available port on `127.0.0.1`. Every thread
shares the same graph. Other local users can access this service.
Read the [operating boundary](../SECURITY.md) before starting it.

Try the [complete example](../examples/parallel_queries.py) with
the graph from [Your first network](installation.md#your-first-network).

```sh
uv run --no-project --python 3.13 --with ./dist/*.whl python -IB examples/parallel_queries.py "$D/demo.viafold"
```

A pool of threads can submit different queries to one client. Use
`map` to consume the answers in input order. Join the threads and
finish or close each iterator before leaving the service context.

```python
from concurrent.futures import ThreadPoolExecutor

import viafold

with viafold.serve("demo.viafold", workers=4, routing_threads=4) as client:
    def arrival(at_s: int) -> int | None:
        trip = client.route(
            date=20260715, at_s=at_s,
            origin=(-77.05, 38.9), destination=(-77.03, 38.91),
            limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
        )
        return None if trip is None else trip["arrival_s"]

    with ThreadPoolExecutor(max_workers=4) as pool:
        print(list(pool.map(arrival, [28500, 28738, 28739, 28800])))
```

### Connect to a running service

Start [the server](http.md#start-a-server) separately when more than
one program needs it. `HttpNetwork` accepts a port number on IPv4
loopback. The first call opens a connection. Leaving this context
closes the client pool and keeps the separate server running.

```python
import viafold

with viafold.HttpNetwork(8787, max_connections=4, timeout_s=30) as client:
    print(client.info()["type"])
```

Both forms expose the same [read-only operations](#methods).
Only `Network` can refresh an operator's snapshots or export to local
files. For [live schedules](http.md#live-schedules), pass `updates`,
`max_age_s` and `refresh_s` to `serve`. An active query pins its own
revision. Successive calls can use different revisions.

### Select independent graphs

Build the two [example graphs and their manifest](graphs.md#start-with-two-networks).
For this example, stop the command-line server and run Python from
the directory containing `graphs.json`. Both timetables use the same
feed key. Ask what 08:00 means for each agency.

```python
from concurrent.futures import ThreadPoolExecutor

import viafold

with viafold.serve_graphs("graphs.json", workers=2) as graphs:
    def utc(name: str) -> str:
        graph = graphs.network(name)
        clock = graph.clock(date=20260715, times=[{"at_s": 28800}])
        return clock["times"][0]["utc"]

    with ThreadPoolExecutor(max_workers=2) as clients:
        print(list(clients.map(utc, ["early", "late"])))
```

```text
['2026-07-15T12:00:00Z', '2026-07-14T23:00:00Z']
```

Use `viafold.HttpGraphs(8787, max_connections=4)` in place of
`serve_graphs(...)` to connect to a running directory. The context
owns one bounded pool. `graphs.network(name)` returns a read-only
`HttpGraph` view. Share it across threads. Selecting another ID
opens no new pool. The ID goes on every request, even when two
views reuse a socket. Finish readers before closing the pool.
Views stop accepting requests when their pool closes. Set optional
[per-ID limits](graphs.md#limit-requests-per-graph) in the manifest
to bound active and waiting requests across all clients.

To use one ID with its own pool, pass `graph_id="early"` to
`HttpNetwork`. Omit the argument for the original fixed server.
Use the [ID syntax and sizing rules](graphs.md#select-a-graph).
The client checks the ID locally. The server checks its existence
on each request. An ID is public to local clients who know it.
It grants no access control.

Call `graph.ready()` to probe a named graph without warming it.
A cold, expired or temporarily unavailable view returns `False`.
Use `graph.info()` to load it. Probes share the connection limit
and can fail if the pool is full. A probe without an ID on a
multi-graph service reports only directory readiness. Queries
still require the ID.

`serve_graphs` and `serve` accept the same [server options](#capacity-and-failures)
typed by `ServerOptions`. With `serve_graphs`, put the files,
updates and maximum ages in the manifest. Set `refresh_s` on
the service to check resident files periodically. Each call uses
one graph and pins its own revision. There are no transfers
between independent graphs.

### Capacity and failures

- `serve` and `serve_graphs` default to one worker. Choose 1–8 workers, a shared
  [routing thread limit](http.md#capacity-and-privacy) and an optional
  `query_timeout_s` from 1 to 86,400. The client can hold one connection
  per worker. Setting [`queue_timeout_ms`](http.md#absorb-a-short-burst)
  from 1 to 10,000 allows one additional connection per worker.
  With a timeout set, pass `max_queued` from 1 to 65,535 to set the
  total waiting capacity. The client pool includes workers and
  waiting places up to the server's socket limit.
  Set [`max_connections`](http.md#limit-connections) to bound server sockets
  (default 128). A lower limit also reduces the size of the client pool.
  Use `connection_timeout_s` to set the server deadline for headers,
  idle connections and stalled writes (default 120 seconds).
  On POSIX, `shutdown_timeout_s` gives the child 1 to 86,400 seconds to
  [finish outstanding requests](http.md#stop-a-server) after a stop
  signal. The parent allows three extra seconds before a forced stop.
  Without this option it waits at most three seconds in total.
  On Windows the parent terminates the child immediately. Always
  finish readers before leaving the context.
- On `HttpNetwork` or `HttpGraphs`, `max_connections` limits only that pool
  (default eight). An idle socket can expire between calls. The client
  discards sockets that already show a disconnect before it sends the
  next request. A peer can still disconnect during the call.
- The socket timeout `timeout_s` and the child startup limit
  `startup_timeout_s` default to 120 seconds. Set a positive number
  up to 86,400. The socket timeout applies to individual blocking
  operations. Set the server's query limit separately.
- A row iterator holds its connection from the first read through
  the final count. Close an abandoned iterator to release its place.
  This discards just that connection. A client closed with live
  iterators lets them finish, but exiting `serve` stops the server.
  [Check a full pool](measurements/python-readers.md#close-a-full-pool)
  with both upload modes.
  Open a new handle after a fork. Both clients reject attempts to
  resume an inherited iterator in a child process.
- In the development client, `matrix`, `journey_matrix` and
  `journey_durations` check the [requested axes](protocol.md#check-a-complete-matrix-reply)
  in both transports. A wrong clock, index, width or final count
  raises `ViafoldError`. The local process or the affected HTTP
  connection closes. Discard every row of that request. In 0.1.0,
  compare the requested and returned dimensions yourself. An end
  count can match a shortened reply.
- `BusyError.source` is `"client"` for a full pool or `"server"` for
  an explicit refusal. The client never retries. Apply a bounded retry
  policy only for a known refusal. A transmission failure cannot tell
  you whether the server ran the query.
- `GraphCapacityError` means there is insufficient reserved memory
  for the request. `SnapshotUnavailableError` means the graph or
  its configured inputs are unavailable or expired. Neither error
  represents an unreachable destination.
- `WorkerUnavailableError` means the server could not start a
  worker after admitting the request. This is a separate
  [503 response](http.md#handle-failures) from `BusyError`.
  It may arrive after permission to upload. Check server resources.
  A partial reply or a worker failure with status 500 raises
  `ViafoldError`. The client never resends the request.
- `QueryError` covers rejected queries. Its subclass `UnknownGraphError`
  identifies an unknown graph ID. All these service exceptions inherit
  from `ViafoldError`. A malformed reply, timeout or transport failure
  raises `ViafoldError`. Discard partial results.
- Requests are limited to 1 MiB. Each HTTP response line including its
  newline defaults to at most 64 MiB. Set `max_record_bytes` to adjust
  this limit. A large record can require additional memory for decoded
  Python objects. Use smaller chunks when many readers run together.

### Wait before uploading a large request

When workers are occupied, the server can refuse an upload before
reading the body. For large matrices, pass `wait_for_admission=True`
to `serve` or `HttpNetwork` to send the headers first. The client
encodes the request to check its size, then waits for HTTP
`100 Continue` before sending the body. This adds a round trip on
admission and avoids transmitting the body on refusal. The server
[queue timeout](http.md#absorb-a-short-burst) controls how long a
worker can take to become available. Set the client socket timeout
long enough to receive that decision.

```python
import viafold

with viafold.serve(
    "demo.viafold", workers=2, queue_timeout_ms=1000,
    max_queued=6, wait_for_admission=True,
) as client:
    rows = client.matrix(
        date=20260715, departures_s=[28500, 28800],
        origins=[(-77.05, 38.9)],
        destinations=[(-77.04, 38.905), (-77.03, 38.91)],
        limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    )
    print([row["minutes"] for row in rows])
```

The [transfer example](first-journey.md) prints
`[[15, 35], [None, None]]`. By default the client uploads immediately.
A broken write can still leave a complete refusal on the same socket.
In that case the client checks the response and reports
`BusyError("server")`. A partial response, conflicting headers, a
timeout or an unexpected refusal after permission is a transport
error. Close the failed request and discard partial output. Neither
mode resends the request. See the [upload measurements](measurements/python-readers.md#confirm-large-uploads-from-python)
with one and 32 clients.

## Reuse the import between runs

Use the same dedicated graph name and settings from the first call.
The [import cache](installation.md#reuse-a-saved-graph-after-checking-its-inputs)
checks every input file. Use `Network` directly for a previously selected
graph when you do not need to compare it with the original sources.

```python
import viafold

result = viafold.build_cached("input", "service.viafold")
print(result.status)
with viafold.Network("service.viafold") as network:
    print(network.info()["stops"])
```

`CachedBuild.status` is `"created"`, `"reused"` or `"rebuilt"`.
`CachedBuild.warnings` is a tuple of messages, as returned by
`viafold.build`. The same profile and pedestrian boundary options apply.
Keep the directory stable during this call. A failed refresh raises
`ViafoldError`. Readers already open keep serving their earlier graph.
Reopen the handle to select the new graph.

## Convert a local time

Use the graph's time zone to get routing seconds. No host time zone
configuration is needed. The [demo](../README.md#try-it) arrival
at 08:30:01 is 12:30:01 UTC in July.

```python
import viafold

with viafold.Network("demo.viafold") as network:
    clock = network.clock(
        date=20260715,
        times=[{"local": "2026-07-15T07:55:00"}, {"at_s": 30601}],
    )
    print(clock["times"][0]["at_s"])  # 28500
    print(clock["times"][1]["utc"])   # 2026-07-15T12:30:01Z
```

On 1 November 2026 the agency clock shows 01:30 twice. Pass either
`{"instant": "2026-11-01T01:30:00-04:00"}` or
`{"instant": "2026-11-01T01:30:00-05:00"}` with `date=20261101`.
These correspond to 1,800 and 5,400 seconds respectively. The
[service origin](protocol.md#convert-a-service-clock) is 05:00 UTC
that day. To query an earlier instant, anchor the search on the
previous service day and choose the appropriate
[overnight options](protocol.md#overnight-trips).

## Which lines serve this stop?

```python
import viafold

with viafold.Network("demo.viafold") as network:
    stop = network.stops(text="Transfer", date=20260715)["stops"][0]
    query: viafold.RoutesQuery = {
        "feed": stop["feed"], "stop": stop["id"],
        "date": 20260715, "max_results": 1,
    }
    while True:
        page = network.routes(**query)
        for line in page["routes"]:
            print(line["id"], line["example_trip"])
        cursor = page["next"]
        if cursor is None:
            break
        query["after"] = cursor
```

The example prints `R1 T1` and `R2 T2`. Use
[the catalogue](catalogue.md) for map bounds and radius searches.
Read `network.info()["dropped_trips"]` for import exclusions per feed.

## Which platforms are within a five-minute walk?

```python
import viafold

with viafold.Network("demo.viafold") as network:
    result = network.stop_access(point=[-77.05, 38.9], walk_minutes=5)
    for stop in result["stops"]:
        print(stop["feed"], stop["id"], stop["seconds"])
```

The demo prints `fixture A 1`. For the last walk, pass the destination
and `direction="from_stops"`. Check `status` when the list is empty
and `truncated` when you need every match. Walking time excludes the
wait for a vehicle.

To [allow more time on stairs](stations.md#allow-more-time-for-stairs),
pass `stairs_time_factor=2.0` to `network.stop_access` and
`policy={"stairs_time_factor": 2.0}` to `network.route`. Use the same
multiplier in both calls when comparing platform access.

Pass `pathway_timing="walk_speed"` to `network.station_path` or
`network.stop_access` to accumulate indoor walking times in milliseconds.
Use `policy={"pathway_timing": "walk_speed"}` for journeys. The
[station guide](stations.md#choose-how-station-walks-are-timed) gives
an example where this catches an earlier train. The `"otp"` option
can price a descent at zero seconds. The default is `"per_step"`.

When the point is [a known entrance](stations.md#start-at-a-known-entrance),
use `exact_entrances=True` with `network.stop_access` and
`policy={"exact_entrances": True}` with `network.route` or
`network.journey_matrix`. Use `stop.get("at_entrance", False)` on a
stop result or `snap.get("at_entrance", False)` on a journey snap to
identify a walk that skipped the street connector.

Pass `policy={"prefer_less_walking": True}` to a transit route or
journey matrix to [prefer less walking](protocol.md#prefer-less-walking)
at the same arrival time and boarding count. Inspect
`result["journey"]["waitingSeconds"]` on a successful route. The
alternative can involve a longer wait.

To keep a two-minute margin after the walk and the timetable's
minimum transfer interval, pass
`policy={"transfer_slack_s": 120, "transfer_slack_mode": "after_minimum"}`
to `network.route` or `network.journey_matrix`. The default allows
that margin to overlap the [published minimum](protocol.md#calendars-and-transfer-rules).

For a line without fixed departures, allow estimates and pass
`policy={"frequency_wait": "full_headway"}` to reserve a whole interval.
The [default](protocol.md#frequency-waits) uses half a headway. Inspect
`leg["quality"].get("frequency_wait")` on each transit leg to see which
assumption supplied a boarding. Both settings leave scheduled departures
and sampled matrices unchanged.

## When does the next vehicle leave?

```python
import viafold

with viafold.Network("demo.viafold") as network:
    board = network.stop_board(
        date=20260715, feed="fixture", stop="X", start_s=29400, end_s=29701
    )
    for entry in board["entries"]:
        print(entry["trip"], entry["time_s"])
```

This prints `T2 29700`. Use `event="arrival"` to see `T1 29400`.
Pass `allow_estimates=True` to include predictions and headway periods.
Read `entry["period"]` if `time_s` is `None`. No individual departure
is known for that interval.

## Compare departure times

Use the [journey window](protocol.md#sample-a-journey-window) to
sample a range and retrieve each winning vehicle sequence once.

```python
import viafold

with viafold.Network("demo.viafold") as net:
    window = net.journey_window(
        origin=[-77.05, 38.9], destination=[-77.03, 38.91],
        date=20260715, at_s=28737, through_s=28739, step_s=1,
        max_results=3, limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    )
    for choice in window["choices"]:
        trip = choice["candidate"]
        print(choice["at_s"], trip["departure_s"], trip["arrival_s"])
```

This prints `28738 28738 30601`. Inspect `window["samples"]` for the
two clocks selecting that trip and the third, unreachable clock.
With `arrive_by=True`, `at_s` is an arrival deadline. Ranks start
at one. A rank larger than the length of `choices` describes an
omitted itinerary when `truncated` is true.

## Compare service and vehicle needs

The [service guide](service.md) explains why distinct vehicles and the
peak number of simultaneous trips can differ. The following example
uses the same graph as the first query. Keep reading through the
network summary even when individual runs are requested.

```python
import viafold

with viafold.Network("demo.viafold") as net:
    for band in net.supply(date=20260715, bands=[(28800, 32400)]):
        if band["kind"] == "band":
            print(band["route"], band["trips"], band["running_s"])
        else:
            print("Single calls excluded", band["single_calls"])

    for row in net.fleet(
        date=20260715,
        grid={"start_s": 28800, "end_s": 30601, "step_s": 300},
    ):
        if row["kind"] == "summary" and row["route"] is None:
            print(row["vehicles"], row["peak"], row["in_service"])
```

The example prints two assigned vehicles, one at the peak and seven
observations. Set `include_runs=True` to examine each vehicle's trip
sequence. On large networks, consume those rows as they arrive.

## Count riders on each segment

In the [tutorial](first-journey.md) output directory, open the graph. The following
request covers one group changing lines. `by_trip=True` adds the
individual run rows to the pooled pattern totals.

```python
import viafold

with viafold.Network("example.viafold") as net:
    for row in net.assign(
        query={
            "date": 20260715,
            "at_s": [28500],
            "origins": [(-77.05, 38.9)],
            "destinations": [(-77.03, 38.91)],
            "limits": {"walk_minutes": 3, "trip_minutes": 60, "rides": 2},
        },
        demand=[{"origin": 0, "destination": 0, "passengers": 12.5}],
        by_trip=True,
        capacity={"default": 20, "rules": [
            {"kind": "trip", "feed": "fixture", "trip": "T1", "capacity": 10}
        ]},
    ):
        if row["kind"] == "trip":
            print(row["trip"], row["occupancy"]["load_factor"])
        elif row["kind"] == "segment":
            print(row["route"], row["from"], row["to"], row["load"])
        elif row["kind"] == "summary":
            assert row["transit"] == 12.5
            assert row["boardings"] == 25
            assert row["crowding"]["over_capacity"] == 1
```

T1 has a load factor of 1.25, T2 of 0.625. Omit `capacity` to skip the
[occupancy comparison](assignment.md#check-vehicle-occupancy).
Finish the iterator so the client verifies the terminal count.
The [assignment guide](assignment.md) explains how to add weights,
read headway services and account for transfers.

## Split riders by frequency

On the same tutorial graph, count all vehicle starts in a half hour.
The two services each run once. Allow estimates explicitly.

```python
import viafold

with viafold.Network("example.viafold") as net:
    for row in net.assign_frequency(
        query={
            "date": 20260715,
            "at_s": [28800],
            "origins": [(-77.05, 38.9)],
            "destinations": [(-77.03, 38.91)],
            "allow_estimates": True,
            "policy": {"board_slack_s": 0, "transfer_slack_s": 0},
            "limits": {"walk_minutes": 3, "trip_minutes": 60, "rides": 2},
        },
        window_s=1800,
        demand=[{"origin": 0, "destination": 0, "passengers": 12}],
        by_pair=True,
    ):
        if row["kind"] == "pair":
            mean = row["journey"]
            assert mean["status"] == "found" and mean["estimated"]
            assert mean["waiting_s"] == 1800
        elif row["kind"] == "summary":
            assert row["boardings"] == 24 and row["transfers"] == 12
```

Read [how the model chooses lines](frequency-assignment.md) before
interpreting the waits. For vehicle capacity use `assign` instead.

## Select sites using a journey clock

The Python methods take a matrix query as a dictionary without `op`.
Use `departures_s` for a sampled matrix or `at_s` for a detailed one.

```python
import viafold

query: viafold.JourneyMatrixQuery = {
    "date": 20260715,
    "at_s": [28500],
    "origins": [(-77.05, 38.9)],
    "destinations": [(-77.04, 38.905), (-77.03, 38.91)],
    "limits": {"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
}
with viafold.Network("demo.viafold") as network:
    result = network.facilities(
        query=query, demand=[5],
        model={"kind": "max_cover", "count": 1, "cutoff_s": 2100, "exact_node_limit": 100},
    )
    ratios = network.catchment(query=query, demand=[5], supply=[10, 20], cutoff_s=2100)
    print(result["sites"], ratios["index"], ratios["unreached_supply"])
```

The first site is reachable in 901 seconds. The second takes 2,101
seconds, so its 20 units are unused. The printed values are
`[0] [2.0] 20.0`. Read [facility planning](facilities.md) for the
distinction between a coverage decision and a supply ratio.

## Checking several arrival deadlines

The transfer fixture needs one second to reach the destination from the
last stop. Moving the deadline from 08:30:00 to 08:30:01 changes the answer.
Use `journey_matrix` to check many such deadlines against the same network.

```python
import viafold

with viafold.Network("demo.viafold") as net:
    for row in net.journey_matrix(
        date=20260715, at_s=[30600, 30601], arrive_by=True,
        origins=[(-77.05, 38.9)], destinations=[(-77.03, 38.91)],
        limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    ):
        cell = row["cells"][0]
        if cell["status"] == "found":
            print(row["at_s"], cell["departure_s"], cell["arrival_s"])
        else:
            print(row["at_s"], cell["status"])
```

The first row reports `unreachable`. The second gives a departure of
28,738 and an arrival of 30,601. `estimates_required` means a strict
search returned no trip and an estimate would allow one.

### Read elapsed seconds

Use [`journey_durations`](protocol.md#duration-only) with the same arguments
when the output you need is travel time. The two index lists distinguish
estimates from strict rejections. An unreachable destination is `None`
and absent from both lists. A zero is a valid result.

```python
import viafold

with viafold.Network("demo.viafold") as net:
    rows = list(net.journey_durations(
        date=20260715, at_s=[30600, 30659], arrive_by=True,
        origins=[(-77.05, 38.9)], destinations=[(-77.03, 38.91), (0, 0)],
        limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    ))
    assert [r["duration_s"] for r in rows] == [[None, None], [1863, None]]
    assert all(not r["estimated"] and not r["estimates_required"] for r in rows)
```

## What if a line closes?

For the [demo](../examples/transfer.py), compare the same two
destinations with and without the second line. The restriction
applies to one call and leaves the graph unchanged.

```python
import viafold

skip: viafold.RouteFilter = {"exclude": [{"feed": "fixture", "route": "R2"}]}
with viafold.Network("demo.viafold") as network:
    for rules in [viafold.Limits(walk_minutes=5),
                  viafold.Limits(walk_minutes=5, route_filter=skip)]:
        rows = list(network.matrix(
            date=20260715, departures_s=[28500], limits=rules,
            origins=[(-77.05, 38.9)],
            destinations=[(-77.04, 38.905), (-77.03, 38.91)],
        ))
        print(rows[0]["minutes"])
```

The rows are `[15, 35]` and `[15, None]`. To restrict travel to selected
lines, use [`include`](protocol.md#select-transit-routes) instead.

For a complete example, [compare access to jobs before and after a closure](first-journey.md#measure-the-effect-of-a-closure).

## Methods

All three entry points support the read-only methods below. Use
`Network` for `refresh` and the `export_*` methods.

All query parameters use the [protocol's units, defaults and limits](protocol.md).
Coordinates are longitude first. The package ships a `py.typed` marker
and [typed request and result fields](../python/viafold/_types.py).
The detailed queries accept a date, an integer second, origin and destination
as keyword arguments. Use `arrive_by=True` for an arrival deadline.

For a particular departure, prefer `route`, `journey_matrix` or
`journey_durations`. The 0.1.0 wheel can miss a faster trip when
vehicles overtake. In a source build, unpriced matrices compare
scheduled arrivals at each stop.
The sampled `matrix` still draws offsets even for `exact_times=1`.
It can also count transfers that violate a GTFS prohibition or minimum
wait. This can change `accessibility` counts. See [the examples and how
to count destinations at a fixed time](accuracy.md#choose-between-sampled-and-scheduled-times).

| Method | Result |
| --- | --- |
| `network.info()` | Inventory, format revision and source diagnostics |
| `network.clock(date=…, times=…)` | [Service seconds and local, UTC and Unix timestamps](protocol.md#convert-a-service-clock) in input order |
| `network.alerts()` | Operator text and selectors for [loaded snapshots](realtime.md) |
| `network.refresh()` | Reload all configured local updates and return snapshot metadata |
| `network.stops(text=…)`, `network.routes(feed=…, stop=…)` | [Pages of stops and lines](catalogue.md), with optional service date |
| `network.stop_board(feed=…, stop=…, date=…, start_s=…, end_s=…)` | [Departures or arrivals](protocol.md#check-departures-and-arrivals), including optional predictions |
| `network.stop_access(point=…, direction="to_stops")` | [Walking times to or from platforms](protocol.md#walk-to-or-from-stops) and the street projection |
| `network.snap(points, mode="walk")` | One projected point or `None` per input |
| `network.timetable(date=…, feed=…, trip=…)` | Dated trip or frequency template, or `None` |
| `network.route(**query)` | One candidate or `None` |
| `network.plan(max_options=5, **query)` | List of alternatives |
| `network.journey_window(through_s=…, step_s=…, max_results=…, **query)` | [Distinct journeys across sampled clocks](#compare-departure-times) |
| `network.via(visits=stays, **query)` | Chain of journeys with visit times, or `None` |
| `network.assign(**query)` | [Weighted passengers](assignment.md) on segments, vehicles, lines and platforms |
| `network.supply(**query)` | [Service bands](protocol.md#service-and-fleet) with frequency, running times and cycle estimates |
| `network.assign_frequency(**query)` | [Expected loads and waits](frequency-assignment.md) for riders taking the first suitable line |
| `network.fleet(**query)` | [Vehicle assignments and summaries](protocol.md#service-and-fleet) by line and for the network |
| `network.journey_matrix(**query)` | Iterator of [journey rows](protocol.md#journey-matrix) for fixed departures or arrival deadlines |
| `network.journey_durations(**query)` | Iterator of [duration rows](#read-elapsed-seconds) with nullable seconds and destination indices |
| `network.export_journey_durations(file, **query)` | [File summary](export.md#journey-times) for elapsed seconds and status |
| `network.export_journey_matrix(file, **query)` | [File summary](export.md#journey-times) for detailed times and status |
| `network.export_matrix(file, **matrix)` | [File summary](export.md) for all OD cells |
| `network.export_accessibility(file, **fields)` | [File summary](export.md) for scores by cutoff |
| `network.matrix(**matrix)` | Iterator of rows with `minutes` and percentile |
| `network.facilities(query=…, demand=…, model=…)` | [Selected sites](protocol.md#facilities-and-catchments), assignments and objective |
| `network.catchment(query=…, demand=…, supply=…, cutoff_s=…)` | Supply per resident and unused supply |
| `network.accessibility(opportunities=columns, cutoffs=minutes, **matrix)` | Iterator of weighted scores |
| `network.reach(date=…, at_s=…, origin=…, cutoffs=…)` | Grid metadata, projection and GeoJSON `collection` |
| `network.records(request)` | Raw dictionaries from a complete protocol request, including `op` in the input |

Use `limits={"adjacent_days": True}` for [overnight changes](protocol.md#overnight-trips).
The journey clock keeps its anchor date. Each transit leg records the
actual service date and, if different, its offset in seconds.

## Streams, errors and cancellation

With `Network`, consume a row iterator to completion before sending
another query. With `HttpNetwork`, each iterator uses one connection.
The wrapper validates the final row count. For passenger assignment
it also requires a single summary after all other rows. Keep partial
output in a temporary location until the iterator finishes successfully.
A `None` value for an unreachable destination has a different meaning
from an exception during the calculation.

In a development build catch `ViafoldError` and inspect the
[code and suggested action](installation.md#recover-from-a-failed-request).
All suggestions come from the client. A failed operation never
triggers an automatic retry.

```python
import viafold

with viafold.example_network() as net:
    try:
        list(net.records({"op": "info", "extra": True}))
    except viafold.QueryError as error:
        assert error.code == "invalid_query"
        print(error.recovery)
    assert net.info()["stops"] > 0
```

A missing or incompatible graph can fail before the first query.
For a named network the first call may trigger the load. Inspect
`SnapshotUnavailableError.code` to distinguish a graph file error
from a failed update. `unknown_graph` means an ID was not configured.
`engine_interrupted` can indicate a stopped command, closed socket
or incomplete frame. A lost connection does not establish whether
a request ran. Discard earlier rows and close the failed handle.
Unclassified errors have `viafold_error` or `query_failed`. An older
binary may lack the status needed to identify a startup problem.

- `QueryError` means the input was rejected. The same network can
  accept a corrected query.
- `ViafoldError` also covers process and framing failures. Close the
  network and open a fresh one if the child has failed.
- With `Network`, calling `rows.close()` before a matrix finishes
  terminates the child. Reopen the network before further use.
  With `HttpNetwork` this closes only the corresponding connection.
- A `Network` accepts one operation at a time. Never share an inherited
  handle after `fork`. For concurrent programs use the [local HTTP service](http.md).
- `viafold.executable()` returns the binary belonging to the installed
  distribution. Only use the optional `binary=` override with a trusted,
  compatible build. Paths are passed without invoking a shell.

For many destinations, prefer one matrix query to many process launches.
Choose accessibility when the required product is a score. Use `journey_matrix`
for deadlines and `route` for legs. Minutes in `matrix` are rounded.
