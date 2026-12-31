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

## Start at a known entrance

A passenger waiting at gate N can walk straight to the platform.
The usual coordinate search approaches the gate from the street.
When the point is the gate itself, that approach can mean walking
out to the street and back. On the [example graph](#reproduce-a-transfer),
run these queries with the standard profile.

```sh
D=$(mktemp -d)
cp tests/fixtures/grid.osm.pbf tests/fixtures/pathways.zip "$D/"
viafold build "$D" "$D/example.viafold"
viafold stream "$D/example.viafold" <<'END'
{"op":"stop_access","point":[-77.05,38.9],"walk_minutes":1,"exact_entrances":true}
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28724,"date":20260715,"policy":{"exact_entrances":true},"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
END
```

| Walk or boundary | Street approach | Exact entrance |
| --- | ---: | ---: |
| Access to A | 16 s | 15 s |
| Latest start for the 08:00 bus with 61 s boarding margin | 07:58:43 | 07:58:44 |
| Transfer between platforms | 30 s | 30 s |
| Exit from B | 8 s | 7 s |
| Earliest arrival when starting at 07:58:44 | No journey | 08:30:07 |

Use `exact_entrances` only when your coordinates identify a public
entrance. It defaults to `false`. A match requires both original GTFS
coordinates to equal the input as binary64 values. The station must
declare the entrance as an endpoint in `pathways.txt`. A shared street
projection, a parent station or a nearby platform is insufficient.

The search considers all matching doors across feeds. For each stop it
chooses the faster of the street approach and the directed station walk.
An exact tie goes to the station walk. The graph profile, gate direction,
station clock, walking limit and boarding rules still apply. The usual
street coverage check and `max_snap_m` still apply even at a door.

On a selected station walk, the corresponding journey snap has
`at_entrance: true` and `connector_ms: 0`. Its `street` and `gap_m`
describe the unused projection. In `stop_access`, read `at_entrance`
on each stop. The shared snap describes the street alternative.
The flag is omitted when false. Transfers, direct street walks and the
sampled matrix keep their usual rules. See the [boundary tests](../tests/stations/entrances.rs)
and [comparison with OTP](reference-checks.md#compare-exact-entrances).

## Cross a street between platforms

A walk between two stations can include two directed pathways and a
street search in between. Viafold [filters streets](../crates/kernel/src/street/labels.rs)
when projecting a door. A walk can follow a connected footway through
a tunnel or a covered section. The linker will not place a new street
connection on a way tagged `tunnel=yes` or `covered=yes`. A nearby
street at another level may still be selected. Check the source map
before treating a straight connector as a usable passage.

The [fixture](../tests/stations/streets.rs) places a one-way exit at a
bend, 4.45 m from a parallel street. Change only the tags on the bent
path. With a surface footway the rider doubles back along the bend.
With a tunnel or covered footway the exit links to the parallel street.
All three maps still allow walking along the full path in both directions.

| Way at the exit | Walk between platforms at 1 m/s | Largest margin in a 300 s connection |
| --- | ---: | ---: |
| Surface footway | 232 s | 68 s |
| Tunnel or covered footway | 158 s | 142 s |

These times include a six-second exit, turns and a nine-second entry.
Raising either margin by one second adds ten minutes to the trip.
See [the transfer comparison](accuracy.md#separate-the-projection-from-the-transfer)
for a case where moving the projection changes the selected vehicle.

## Choose how station walks are timed

A train departs five minutes after the passenger arrives. With a
61-second transfer margin, the passenger has exactly 239 seconds to
change platforms. Two passages measure 119.4 m and 119.6 m. At 1 m/s,
rounding each passage up costs 240 seconds. Carrying the fraction
across the change costs 239. The difference decides which train the
passenger can board.

Try [this synthetic case](../tests/stations/timing.rs) on a single graph.

```sh
D=$(mktemp -d)
cp tests/fixtures/grid.osm.pbf tests/fixtures/station_clock.zip "$D/"
viafold build "$D" "$D/example.viafold"
viafold stream "$D/example.viafold" <<'END'
{"op":"station_path","feed":"station_clock","from":"H:1","to":"H:2"}
{"op":"station_path","feed":"station_clock","from":"H:1","to":"H:2","pathway_timing":"walk_speed"}
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28500,"date":20260715,"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}}
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28500,"date":20260715,"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2},"policy":{"pathway_timing":"otp"}}
END
```

The two paths cost 240 and 239 seconds. The journeys arrive at
08:40:08 and 08:30:08, respectively. All three models respect
direction, access restrictions, physical limits and published times.
Use `pathway_timing` at the top level on `station_path` and `stop_access`.
Pass it inside `policy` on [detailed journeys](protocol.md#detailed-route),
journey matrices and passenger assignment. The sampled matrix keeps
the original model.

| Model | Untimed pathways |
| --- | --- |
| `per_step` (default) | Round each link up to whole seconds. On stairs without a published length use one second per step. Charge at least one second per link. |
| `walk_speed` | Use positive length, then separation between **positioned** endpoints, then 0.4 m per stair in either direction. A priced link without any span or stair count takes one second. |
| `otp` | Apply the [OTP 2.10 pathway clock](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/street/src/main/java/org/opentripplanner/street/model/edge/PathwayEdge.java#L98-L132) for comparisons. An unpositioned endpoint can use the parent anchor. Without a positive span only an **ascending** count supplies time. A descent or gate can take zero seconds. |

Both speed-based models divide the span by the walking speed, truncate
to milliseconds per pathway and round the completed walk up to seconds.
`walk_speed` retains at least a millisecond on positive spans.
Spherical endpoint distances use a radius of 6,371,010 m for timing.
The graph retains its original physical distance for budgets.
The `seconds` on a step are its contribution to the rounded walk.
A short step can contribute zero after a preceding rounding. Read
`duration_ms` for its individual time in either speed-based model.
The default omits this field.

For lifts, `otp` adds a 90-second boarding allowance to a published
travel time. `walk_speed` uses that published time on its own. If
the time is absent both speed-based models allow 90 seconds plus
20 seconds per level, truncating the ride to whole seconds. Use the
absolute difference of distinct [level indices](https://gtfs.org/documentation/schedule/reference/#levelstxt)
on two regular stops, otherwise assume one level. A malformed or
duplicate level in a table needed for untimed lifts fails import.
The graph profile still determines whether the lift is usable.

The comparison clock covers individual edges. OTP also weighs
walking effort, selects street links, applies transfer preferences
and filters alternatives. [Check both the edge times and the selected
journeys](reference-checks.md#compare-station-walking-times) before
interpreting the result. A zero-time descent or a parent anchor can
be a poor estimate for a passenger.

### Reading existing graphs

New builds write format 8. This retains source lengths before rounding
to millimetres and the level spans of untimed lifts. Format 7 networks
still load and save as format 7. Their pathway lengths have millimetre
precision and their untimed lifts assume one level. Check
`info.graph_format`. Rebuild from source to recover the extra fields.
Keep the earlier file if older readers need it.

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

## Check the direction of a moving stairway

Build a new graph to apply [directional access](../crates/kernel/src/street/labels.rs)
from OSM. A saved graph keeps the permissions it was built with.

- For `highway=steps` and `highway=footway`, [`conveying=forward`](https://wiki.openstreetmap.org/wiki/Key:conveying)
  allows travel only in node order. `backward` requires the reverse
  order. The incline alone says nothing about permitted travel.
- A [pedestrian one-way restriction](https://wiki.openstreetmap.org/wiki/Key:oneway:foot)
  still applies. [Directional foot restrictions](https://wiki.openstreetmap.org/wiki/Key:foot:backward)
  such as `foot:forward=no` or `foot:backward=private` remove that
  direction. These rules never reopen a closed path. Conflicting
  restrictions can remove both directions.
- `conveying=yes` gives no direction and `reversible` gives no current
  operating state. Without another restriction a static graph can
  still use either direction. A route cannot confirm the live setting.
  Time-dependent foot restrictions are outside this check.
- The [profile](#choose-a-profile) still excludes steps on step-free
  and wheelchair graphs. A street escalator uses walking speed. Its
  direction does not trigger a fixed-stair time multiplier or apply an
  operator's GTFS pathway clock.

### Enter and leave a one-way footway

A point can project onto either end of a linkable one-way walking
segment, even when every path at the junction is one-way. Only graph
vertices count. A bend in the middle of a moving walkway provides no
extra entrance. A point midway along the path can still project to a
landing some distance away. Check the [gap](protocol.md#check-projections)
or use `max_snap_m` to limit the approach. At equal distance a two-way
projection wins. A [covered way](#cross-a-street-between-platforms)
still needs a connection through an eligible street.

On the [landing maps](../tests/streets/landings.rs), both stops use
the same one-way segment. At 1 m/s the walk across takes about 173 s.
The return needs a detour of over 390 s. Only the first walk fits
between a vehicle arriving at 08:10 and a departure at 08:15.
Reversing the map tag swaps which riders can make the connection.

### Keep a connected entrance or exit

The map also has a branch with only one connection to the network.
It can lead into the station or out to the street. That direction
matters for routing. An entrance can serve a boarding even when
passengers must use another exit on their way home.

The [one-way spur test](../tests/streets/landings.rs) places a stop
about six metres past the last landing. The walk to that stop takes
180 seconds at 3.6 km/h in the allowed direction. Increasing the limit
to an hour does not create a way back. Reversing the map direction
swaps access and egress, including after saving and loading the graph.
See the [public comparison](reference-checks.md#trace-the-one-way-approach)
for a similar case with a railway stop.

An independent clock check uses the spur as the **last walk**.
Start at 07:55 and get off at 08:10. The
[analytical calculation](../crates/kernel/src/transit/matrix.rs)
converts the accumulated walking cost to 179 whole seconds.
It gives 1,079 seconds in total, displays 17 minutes and counts the
destination strictly before 18 minutes. The
[detailed walk](../crates/kernel/src/street/p2p.rs) takes 180 seconds.
Arrival is 08:13:00, exactly 1,080 seconds after departure. Use
[journey durations](protocol.md#duration-only) when a one-second
difference matters. Both searches respect the same direction.

When building the graph, Viafold counts the distinct vertices in
each group of streets connected on foot in at least one direction.
It keeps groups of 40 vertices or more. A [profile](#choose-a-profile)
that excludes a staircase may disconnect a whole group. A vehicle
road closed to walkers cannot join two groups. The check runs before
adding station links. A small, isolated path can therefore disappear
even beside a stop. See the [component tests](../tests/stations/streets.rs).

### Walk from the exact end of a street

With `walk_intersections`, the clock keeps milliseconds until the
end of a walk. At the final vertex the remaining street distance is
zero. Traversing the complete segment costs its stored length.
The [off-street connector](protocol.md#check-projections) still counts.

At 1 m/s, a 10.995 m walk takes 11 s after rounding. Charging 10 mm
from an adjacent street by mistake would give 12 s. A real connector
of 12 mm also makes the walk take 12 s. The [test](../crates/kernel/src/street/p2p/tests.rs)
distinguishes all three cases. This correction leaves the sampled
matrix clock and the default untimed street calculation unchanged.

### Check a timed transfer

In the [test network](../tests/streets/directions.rs) a rider has
300 seconds to change platforms. A 60-second margin leaves four
minutes of walking. At 1 m/s the escalator diagonal takes about
206 seconds. The return via two sides of the block takes over 280
seconds. Only the first direction makes the connection.

```sh
D=$(mktemp -d)
cp tests/fixtures/station_directions.osm.pbf tests/fixtures/walking_transfer.zip "$D/"
viafold build "$D" "$D/example.viafold"
viafold stream "$D/example.viafold" <<'END'
{"op":"route","origin":[-77.05,38.9],"destination":[-77.03,38.91],"at_s":28500,"date":20260715,"policy":{"board_slack_s":0,"transfer_slack_s":60},"limits":{"walk_minutes":5,"walk_kmh":3.6,"trip_minutes":60,"rides":2}}
{"op":"route","origin":[-77.03,38.91],"destination":[-77.05,38.9],"at_s":28500,"date":20260715,"policy":{"board_slack_s":0,"transfer_slack_s":60},"limits":{"walk_minutes":5,"walk_kmh":3.6,"trip_minutes":60,"rides":2}}
END
```

The first trip arrives at 08:30:01. The reverse query returns a null
candidate. Reducing the transfer margin to zero lets both riders
board. Check the [clock comparison](accuracy.md#separate-the-projection-from-the-transfer)
before comparing escalator durations across engines.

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
| `pathway_timing` | [Clock model](#choose-how-station-walks-are-timed) for declared pathways |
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
| `stair_count` | Modeled from the signed count with the requested clock |
| `parent_coordinates` | A station anchor supplied at least one missing position for timing only |
| `zero_time` | No elapsed time under the comparison rule |
| `traversal_time_with_wait` | Published lift time plus the boarding allowance |
| `lift_levels` | Lift allowance and a ride estimated from distinct level indices |
| `lift_estimate` | Lift allowance and a one-level estimate |
| `minimum` | Positive minimum for a gate or connector without usable displacement |

`timed` reports a published `traversal_time`, including on lifts with a
separate wait. Only a supplied length sets `measured`.
Missing indoor coordinates never supply a line on the map. A step
without a length or positioned endpoints reports `distance_mm: null`,
as does the complete path if any such step occurs. Street searches
count known horizontal lengths toward their physical limits. An
unlocated, untimed walkway with no usable length is excluded and
counted in `info.unpriced_pathways`. The journey `estimated` flag covers
vehicle clocks only. Assess these walking assumptions separately.
