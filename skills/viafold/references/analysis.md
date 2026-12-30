# Verify one transfer, a service change and two isochrones

Run this example with the installed wheel. It uses only bundled synthetic
data. For another network, replace the service date, points, route key
and job counts. The weights follow the destination order.

```python
import viafold as vf

day = 20260715
origin = (-77.05, 38.900)
transfer, bravo = (-77.04, 38.905), (-77.03, 38.910)
limits = {"walk_minutes": 5, "trip_minutes": 60, "rides": 2}
closed = {**limits, "route_filter": {"exclude": [{"feed": "fixture", "route": "R2"}]}}

with vf.example_network() as net:
    query = dict(date=day, origin=origin, destination=bravo, limits=limits)
    trip = net.route(**query, at_s=28500)
    if trip is None or trip["estimated"]:
        raise ValueError("Expected a scheduled trip")
    print("Arrival", trip["arrival_s"])
    last = trip["journey"]["legs"][-1]
    print("Final leg", last["type"], last["durationSeconds"])
    for deadline in [30600, 30601]:
        option = net.route(**query, at_s=deadline, arrive_by=True)
        print("Deadline", deadline, None if option is None else option["departure_s"])

    for label, rules in [("Both", limits), ("R2 closed", closed)]:
        for row in net.accessibility(
            date=day, departures_s=[28500], origins=[origin],
            destinations=[transfer, bravo], opportunities=[[3, 5]],
            limits=rules, cutoffs=[36],
        ):
            print(label, row["values"][0])

    area = net.reach(
        date=day, at_s=28500, origin=origin,
        cutoffs=[10, 40], zoom=12, limits=limits,
    )["collection"]
    for feature in area["features"]:
        print(feature["properties"]["cutoff_minutes"], feature["geometry"]["type"])
```

```text
Arrival 30601
Final leg walk 1
Deadline 30600 None
Deadline 30601 28738
Both 8.0
R2 closed 3.0
40 MultiPolygon
10 MultiPolygon
```

Arrival at the stop is 08:30:00. The last walk makes the appointment
one second late. For 08:30:01 the latest start is 07:58:58. The traveler
needs one second to reach the first stop and a 61-second boarding margin.
The 36-minute cutoff uses the underlying seconds. Closing R2 only
affects the filtered request.

`area` is a GeoJSON FeatureCollection. Associate contours with
`cutoff_minutes`, preserve polygon holes and inspect `collapsed_rings`
when reporting coverage. Use the point calculation for counts near
a boundary. Ask before exporting precise private locations.

## Handle a busy service

Open one `vf.serve` per shared graph on a trusted host or connect
with `vf.HttpNetwork` to an existing service. Other users on that
host can access the loopback port. Choose independent bounds for
connections, queued work, workers and shared routing threads.
[See the concurrent example](https://github.com/ToniFdezG/viafold/blob/main/examples/parallel_queries.py).

Consume or close each iterator and join the client threads before
stopping the service. When `vf.BusyError` identifies an explicit
refusal, limit retries and respect the caller's deadline. A lost
connection leaves execution uncertain. Discard partial answers
and report the failure. Never retry a whole batch automatically.
