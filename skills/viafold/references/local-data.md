# Build and reuse a local network

Use a private working directory with one trusted `.osm.pbf` and
the matching static GTFS Schedule ZIPs in `input/`. Choose a new
graph path outside that input directory. Avoid placing other ZIPs
in the input directory. A street-only graph needs no GTFS archive.

```python
from pathlib import Path
import viafold as vf

source = Path("input")
for feed in sorted(source.glob("*.zip")):
    report = vf.validate_gtfs(feed)
    if report["high"]:
        raise ValueError(report["issues"])

graph = Path("network.viafold")
warnings = vf.build(source, graph)
print("Build warnings", len(warnings))
with vf.Network(graph) as net:
    info = net.info()
    print("Linked stops", info["linked_stops"], "of", info["stops"])
```

For the bundled synthetic files the output is

```text
Build warnings 0
Linked stops 3 of 3
```

Review import warnings privately. A stop with no population estimate
is unassessed. A sparse-area advisory cannot establish a bad coordinate.
Check service coverage, station entrances and street links separately.
An invalid archive or failed import is an error.

For a repeated import use `vf.build_cached(source, graph)` with a
dedicated managed graph from the first build. Use `vf.Network(graph)`
to open an existing saved graph. Do not mix the two build methods at
one output path. Never overwrite an unknown file.

## Use local times

This second example assumes the synthetic service and points. Substitute
the local date, time and in-bounds longitude and latitude. Query a day
covered by the feed and check exceptions. Keep service seconds above
86,400 for trips after midnight. On a clock-change day use an unambiguous
timestamp. See [the service clock](https://github.com/ToniFdezG/viafold/blob/main/docs/protocol.md#convert-a-service-clock).

```python
import viafold as vf

day = 20260715
with vf.Network("network.viafold") as net:
    reading = net.clock(date=day, times=[{"local": "2026-07-15T07:55:00"}])
    start = reading["times"][0]["at_s"]
    for row in net.matrix(
        date=day, departures_s=[start], origins=[(-77.05, 38.900)],
        destinations=[(-77.04, 38.905), (-77.03, 38.910)],
        limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
    ):
        print(row["minutes"])
```

```text
[15, 35]
```

If only a walking network is available, set `mode="walk"` in the
matrix call. For a strict journey, check `estimated` and distinguish
`estimates_required` in a journey matrix from `unreachable`.
Choose the access profile at build time. Keep changes to one service
or route in the request.
