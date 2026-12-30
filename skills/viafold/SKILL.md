---
name: viafold
description: Compute multimodal travel-time matrices in Python or from the command line with OpenStreetMap (OSM) streets and GTFS schedules. Use for origin-destination travel times, public transit routing, walking or cycling, arrival deadlines, reachable jobs, service changes and GeoJSON isochrones. Supports Viafold graphs and local inputs without a routing server.
---

# Viafold

Choose the smallest calculation that answers the question. Use one graph
for the whole batch. Keep private feeds, saved graphs and coordinates
local. Report the service date, time convention, mode, limits and units
with the result.

## Start from a trusted installation

1. Check for an installed package or command in the user's environment.
   Use Python 3.11 or later. Run `uv run --offline --no-sync viafold --version`
   in an existing uv project or `viafold --version` on the command path.
2. If no package was supplied and the task allows downloads, check
   [release availability and platform support](https://github.com/ToniFdezG/viafold/blob/main/docs/installation.md#install-from-a-wheel).
   For the published PyPI package, run `uv add "viafold==0.1.0" --no-build`
   in the user's uv project. In a new empty directory, run `uv init --bare`
   first. Use the same interpreter for both commands, for example with
   `--python 3.13`. Verify with `uv run --offline --no-sync viafold --version`.
3. If working offline or given a wheel, match it to the OS and CPU
   and check its SHA-256 against a trusted value. With exactly one
   matching wheel under `dist/`, run the following from the user's uv
   project in a shell that expands wildcards.

   ```sh
   uv add --offline --no-index --no-build ./dist/*.whl
   uv run --offline viafold --version
   ```

4. With only a standalone ZIP, verify its digest and extract into an
   empty directory. Follow the [CLI steps](references/command.md).
   If neither package is available, check the [source build instructions](https://github.com/ToniFdezG/viafold/blob/main/docs/installation.md#build-from-source).
   Distinguish an unavailable installation from an unreachable journey.

## Compute a matrix

Run the following with the installed Python interpreter. This synthetic
test needs no files or network. The dates and coordinates are specific
to the example. Replace them when using other inputs.

```python
import viafold as vf

day = 20260715
origin = (-77.05, 38.900)
places = [(-77.04, 38.905), (-77.03, 38.910)]
limits = {"walk_minutes": 5, "trip_minutes": 60, "rides": 2}

with vf.example_network() as net:
    for row in net.matrix(
        date=day, departures_s=[28500, 28800],
        origins=[origin], destinations=places, limits=limits,
    ):
        print(row["departure_s"], row["minutes"])
```

```text
28500 [15, 35]
28800 [None, None]
```

The first trip needs a walk and time to board. A departure at 08:00
misses the first bus. Each row follows input destination order. Minutes
are whole values. Preserve `None` for no trip under these rules and
`0` for a valid result. Treat errors as failures. Finish a generator
before sending another request through the same synchronous reader.

## Continue on the same graph

- For private data, follow [build and query local files](references/local-data.md).
  Use WGS84 **longitude before latitude**, a service date as `YYYYMMDD`
  and seconds from that service day's origin. Convert local times with
  `net.clock`. Check calendar exceptions, overnight service and clock
  changes. Never infer a feed's service dates from today's date.
- For a deadline, use `route` or `journey_matrix` with `arrive_by=True`.
  Preserve seconds, journey status and estimate flags. Do not infer the
  last feasible departure from a whole-minute matrix.
- For a fixed departure, check [the limits of sampled times](https://github.com/ToniFdezG/viafold/blob/main/docs/accuracy.md#choose-between-sampled-and-scheduled-times).
  A sampled matrix can miss a faster trip, draw an offset on a published
  timetable or allow a prohibited transfer. For fixed-time counts,
  use `journey_durations`, compare seconds with the cutoff and sum the
  qualifying destination weights.
- For jobs or services use `accessibility` with weights in destination
  order. For an area use `reach`. [Check the trip, closure and isochrones](references/analysis.md)
  on the synthetic graph. Contours approximate the sampled surface.
- For concurrent readers use [a bounded local service](https://github.com/ToniFdezG/viafold/blob/main/docs/python.md#share-one-graph-across-threads).
  Keep it on loopback on a trusted host. A separate `Network` per
  request loads another copy. Limit workers, routing threads, waiting
  queries and connections. Close iterators on early exit. A full pool,
  timeout or failed request never means zero travel time. See
  [failure handling](references/analysis.md#handle-a-busy-service).
- Stream large results or use [Parquet exports](https://github.com/ToniFdezG/viafold/blob/main/docs/export.md#write-a-file).
