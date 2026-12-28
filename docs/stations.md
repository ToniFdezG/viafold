# Station paths and step-free travel

A train can reach the right station and still leave a passenger on
the wrong side of a gate. Viafold connects the street to the entrances
in [GTFS Pathways](https://gtfs.org/documentation/schedule/reference/#pathwaystxt).
Access, transfers and the final walk use those directed connections.
A platform with explicit street access remains directly reachable.

## Reproduce a transfer

The [synthetic feed](../scripts/make_network_cases.py) has two services
and a station with a short escalator and a longer passage. Enter
through the gate from N to concourse G. The stairs or lift lead to
platform A. Take the bus to H:1, change to a train at H:2 and leave
through the exit gate from B to O.

<picture>
  <source media="(max-width: 640px)" srcset="assets/station-narrow.svg">
  <img src="assets/station.svg" alt="The entry and exit gates are one-way. Stairs take 10 seconds, the lift 45. Between H:1 and H:2 the escalator takes 30 seconds and the passage 245.">
</picture>

The two branches at each change are bidirectional. On a step-free
graph only the lift and the passage qualify. The diagram shows the
paths for this trip. Other entrances are omitted.

From the repository root, with the [CLI installed](installation.md),
use a new temporary directory and run

```sh
D=$(mktemp -d)
cp tests/fixtures/grid.osm.pbf tests/fixtures/pathways.zip "$D/"
viafold build "$D" "$D/example.viafold" --profile step_free
viafold stream "$D/example.viafold" <<'END'
{"op":"info"}
{"op":"station_path","feed":"pathways","from":"N","to":"A"}
{"op":"station_path","feed":"pathways","from":"A","to":"N"}
{"op":"stop_access","point":[-77.05,38.9],"walk_minutes":1}
{"op":"stop_access","point":[-77.05,38.9],"walk_minutes":1,"direction":"from_stops"}
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28500,"date":20260715,"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
END
```

From the street, [stop access](protocol.md#walk-to-or-from-stops)
reports 51 seconds to A on this step-free graph. One second connects
the street to the entrance. The opposite walk finds no platform.
On the standard graph, stairs reduce the same walk to 16 seconds.

The walk from N to A takes 50 seconds. The reverse query returns
`path: null` because the gate is one-way. The bus arrives at 08:10.
Viafold adds the default 61-second boarding margin to the transfer walk.

| Profile | Change at H | Ready for a train | Train | Arrival after final walk |
| --- | --- | --- | --- | --- |
| `standard` | Escalator, 30 s | 08:11:31 | 08:15 | 08:30:08 |
| `step_free` | Passage, 245 s | 08:15:06 | 08:25 | 08:40:08 |
| `wheelchair` | Passage, 245 s | 08:15:06 | 08:25 | 08:40:08 |

A passage of 239.2 m at 1 m/s costs 240 seconds. Counting only 239
would overstate the connection by one second. A regression test
checks this boundary with and without street turn costs in detailed
search and checks the corresponding matrix.

The last eight seconds are the exit gate and a street connector. The
five-minute walk budget applies separately to each leg. The ten-minute
difference in arrival comes from missing the first departure by six
seconds. See the [regression tests](../tests/stations.rs) for deadline,
matrix and walking speed checks.

## Allow more time for stairs

A passenger can use stairs and still need longer to change platforms.
Try this [synthetic transfer](../tests/stair_time.rs) twice with an
eight-minute walking limit.

```sh
D=$(mktemp -d)
cp tests/fixtures/barriers.osm.pbf tests/fixtures/stair_transfer.zip "$D/"
viafold build "$D" "$D/example.viafold"
viafold stream "$D/example.viafold" <<'END'
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28500,"date":20260715,"limits":{"walk_minutes":8,"trip_minutes":60,"rides":2}}
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28500,"date":20260715,"limits":{"walk_minutes":8,"trip_minutes":60,"rides":2},"policy":{"stairs_time_factor":2}}
END
```

The first journey arrives at 08:30:01 (`arrival_s` 30601). Doubling
the time on the stairs costs a connection. The next vehicle arrives
at 08:40:01 (31201). With a five-minute walking limit the slower walk
would exceed the budget.

This setting affects [OSM stairs](protocol.md#detailed-route).
A published station traversal time already includes the operator's
allowance. To exclude stairs entirely, build a step-free graph.

## Choose a profile

Choose once at build time. `info.profile` records the choice. The
same restrictions apply to every query on the saved network, including
analysis, journey alternatives, fare searches and realtime service.
Build a fresh output file to change the restrictions.

| Profile | Walking and station rules | Boarding and alighting |
| --- | --- | --- |
| `standard` | Ordinary pedestrian access and directed station paths | Published pickup and drop-off rules |
| `step_free` | Also excludes tagged barriers, stairs, escalators and known inaccessible nodes | Also excludes vehicles or stops marked inaccessible. Accepts unknowns |
| `wheelchair` | Step-free rules with a positive GTFS declaration at entrances and platforms | Also requires a positive declaration for the trip and both calls |

A child stop or entrance with no declaration inherits the parent
station's value. A generic internal junction does not need its own
boarding declaration. Passengers can stay aboard through a prohibited
call. Vehicles remain in `timetable` even when they cannot be boarded
under the selected profile. Scenario vehicles have no wheelchair
declaration. Adding one to a `wheelchair` network fails.

On public streets the restricted profiles remove pedestrian access on
`highway=steps`, `wheelchair=no` or `limited`, `kerb=raised`, turnstiles,
stiles and kissing gates. A barrier on a node also affects street
segments through the node. These filters leave car and bicycle access
unchanged. See [street tests](../tests/streets.rs).

**Coverage depends on the source.** A positive vehicle declaration
does not guarantee an accessible path. OSM tags can be absent, street
snapping can cross a barrier, and a published lift may be out of
service. Viafold does not monitor equipment or certify accessibility.
Check the returned steps and operating conditions.

The GTFS fields are defined in the [Schedule reference](https://gtfs.org/documentation/schedule/reference/).
See also an [operator example](https://github.com/mbta/gtfs-documentation/blob/master/reference/gtfs.md)
for paths through internal junctions.

## Inspect directional evidence

`station_path` accepts the feed key and two local stop IDs. It searches
the indoor graph alone. Equal times favor shorter paths. Directional
signs, signed gradients and stair counts follow the requested traversal.
A missing node is an input error. A prohibited direction or a disconnected
pair returns a null path.

| Optional constraint | Effect |
| --- | --- |
| `walk_kmh` | Speed from 0.1 to 12 km/h. Defaults to 3.6 |
| `step_free` | Apply the additional step-free filter for this lookup. Cannot loosen a restricted graph |
| `max_distance_mm` | Inclusive physical distance limit. Rejects any step of unknown length |
| `max_slope` | Maximum absolute published slope as a ratio |
| `min_width_m` | Minimum published width in metres |

The last two constraints test reported values only. Inspect nulls in
`slope` and `width_m` when a measurement is essential. Standalone
lookups retain competing labels for speed and distance. Exceeding the
250,000-label bound returns an error.

A journey's walking leg lists the actual `stationSteps` in order.
These seconds **already count** toward the leg duration. Each step
reports its GTFS `pathway` ID or null for a connector inferred from
`stop_access` or a boarding area, its `mode`, source and destination,
directional `sign`, `stairs` and `time_source`.

| `time_source` | Meaning |
| --- | --- |
| `traversal_time` | Operator's fixed seconds, independent of walking speed |
| `length` | Walking time from a published length |
| `coordinates` | Walking time from endpoint separation |
| `stair_count` | If neither length nor time is supplied, one modeled second per stair in either direction |
| `minimum` | Positive minimum for a gate or connector without usable displacement |

Only `traversal_time` sets `timed`. Only a supplied length sets `measured`.
Missing indoor coordinates never supply a line on the map. A step
without a length or positioned endpoints reports `distance_mm: null`,
as does the complete path if any such step occurs. Street searches
count known horizontal lengths toward their physical limits. An
unlocated, untimed walkway with no usable length is excluded and
counted in `info.unpriced_pathways`. The journey `estimated` flag covers
vehicle clocks only. Assess these walking assumptions separately.
