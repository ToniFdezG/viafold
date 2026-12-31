# Reference workload checks

Start with the [r5r example networks](#reproduce-the-r5r-examples)
for a check you can run locally. The [journey comparison](#replay-the-preview-against-otp)
uses archived OpenTripPlanner responses. The [timing study](#routing-setup)
below used older builds and separate, private inputs.

## Cite a reproducible result

For the published version use [CITATION.cff](../CITATION.cff).

> Viafold contributors (2026). *Viafold* (version 0.1.0) [Software].
> [GitHub release](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0).

Record the command or wheel hash, platform and graph format. For a
development build cite the actual commit and build options. For a
container record its [image digest](docker.md) as well as the engine
version. Cite each map, timetable and comparison engine separately.
Record the source version or extraction date, license and input hash
where available. Include the service clock, limits, seeds, percentiles,
treatment of unreachable trips and [measurement procedure](measurements.md).
Publish reproducible synthetic inputs when the originals are restricted.

## Reproduce the r5r examples

How many destinations can you reach in 45 minutes? We checked the
macOS arm64 command from the Viafold 0.1.0 preview `9e12058` against
R5 7.6 via r5r 2.5.0 on 30 December 2026. Each engine built a new
graph from the same streets and schedules. This checks answers only.

On 31 December 2026 the [published 0.1.0](../CITATION.cff) command
from the macOS ARM64 ZIP reproduced the aggregates below, including
both walking controls. These identifiers distinguish the release
and the inputs used for that repeat.

| Item | SHA-256 |
| --- | --- |
| Extracted macOS ARM64 command | `25b85b6c69e1d0b1b6e42802ff6602b6ac3e97ba34c02ef3f1d8b6f0e368a645` |
| [r5r 2.5.0 source archive with example networks](https://cran.r-project.org/package=r5r) | `73fd727c7f1b10fda301a39d3f008ccf2a9794869b917ab02498c8ae4825c0b8` |
| [R5 7.6 JAR](https://github.com/conveyal/r5/releases/tag/v7.6) | `8bf56cd06964c42ff4b776977d3c39118692bdf3349dc01959d899ec20fb289e` |

With the [r5r prerequisites](https://ipea.github.io/r5r/), Java 21,
r5r 2.5.0, data.table and jsonlite available in R, run the
[comparison script](../scripts/compare_r5r.R) from the repository root.
Pass the path to your Viafold command. We used R 4.6.1 and a cached
R5 jar. Allow r5r to fetch its engine on first use if needed.

```sh
Rscript --vanilla scripts/compare_r5r.R /path/to/viafold
```

The script uses temporary copies of the OSM and GTFS files in
`extdata/poa` (Porto Alegre, two feeds) and `extdata/spo` (São Paulo,
frequency service). Keep each `*_hexgrid.csv` in its original order.
Every point serves as both an origin and a destination. We kept the
supplied files unchanged, including the duplicate ID warnings from
R5 on the São Paulo input. These historical extracts represent only
part of each city.

- **Single departure.** Wednesday 15 May 2019, 08:10 local time in
  `America/Sao_Paulo`, one minute, one draw, p50. Repeat with walking
  alone as a control.
- **Window.** Same day, 14:00, three minutes, three draws per minute
  requested, seed 1729. Compare p10, p50 and p90 separately.
- **Limits.** Walk at 3.6 km/h for up to 20 minutes per leg. Allow
  three boardings and 120 minutes in total. Use two routing threads.
  Match each origin, destination and percentile. Preserve unreachable
  pairs separately from zero minutes.

### Differences that affect a trip

At 08:10 both engines returned a time for 31,658 pairs in Porto Alegre.
R5 returned a time for 460 more. Of the shared pairs, 44 took longer
in Viafold. Neither engine found a trip for the remaining 1,473,411
pairs. A single percentage across the entire matrix would obscure
the differences among pairs that at least one engine could reach.

| Sample and time | Both reachable | R5 only | Viafold only | Different times among shared pairs | Largest gap |
| --- | ---: | ---: | ---: | ---: | ---: |
| Porto Alegre · 08:10 p50 | 31,658 | 460 | 0 | 44 | 22 min |
| Porto Alegre · 14:00 p10 | 1,325,396 | 24 | 0 | 1,079 | 23 min |
| Porto Alegre · 14:00 p50 | 1,324,893 | 25 | 0 | 1,107 | 20 min |
| Porto Alegre · 14:00 p90 | 1,324,313 | 24 | 0 | 1,116 | 20 min |
| São Paulo · 08:10 p50 | 80,930 | 0 | 0 | 0 | 0 min |
| São Paulo · 14:00 p10 | 80,250 | 0 | 0 | 0 | 0 min |
| São Paulo · 14:00 p50 | 80,234 | 0 | 0 | 0 | 0 min |
| São Paulo · 14:00 p90 | 80,119 | 0 | 0 | 0 | 0 min |

Every unequal shared time was longer in Viafold. Both walking controls
agreed, including unreachable pairs. The São Paulo grid has 323 points.
At 08:10, 6,749 pairs there had a walking time and 80,930 had a time
when transit was available.

**Check both directions.** Select data rows 11 and 23 of the
Porto Alegre grid, counting from one after the header. At 08:10, R5
returned 43 minutes from 11 to 23 and Viafold returned no trip. Both
returned 43 minutes in reverse. The difference persisted with only
the Trensurb feed. With only EPTC, neither engine found a trip in that
direction. Across all origins, 502 of the 504 differences at 08:10
persisted with Trensurb alone. A [directional walk check](protocol.md#walk-to-or-from-stops)
from the station to point 11 took 973 seconds in Viafold. The reverse
walk found no station within the 20-minute limit. The [map control](#trace-the-one-way-approach) below isolates the cause.

### Trace the one-way approach

The published 0.1.0 command reproduces the difference. On this map
the rail stop `MR` has a 6.049 m straight link to the end of
[OSM way 368222624](https://www.openstreetmap.org/way/368222624).
The sample contains a 7.324 m flight of steps marked `conveying=forward`
and `incline=down`. The ordered way runs **away** from the stop.
Only the stop and that landing can reach the stop on foot in the
rail-only graph. The feed provides no `pathways.txt`. Check the whole
approach from the street even when the stop has a short link.

Check the [direction label](../crates/kernel/src/street/labels.rs)
and [linked landings](stations.md#enter-and-leave-a-one-way-footway).
Viafold keeps the directed walk. In the R5 7.6 graph, both edges of
that way allow walking. Its [permission rules](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/labeling/TraversalPermissionLabeler.java#L454-L462)
check `oneway:foot`. Its [link selection](https://github.com/conveyal/r5/blob/14baaefc66c9851b45a5c53112062395720231ff/src/main/java/com/conveyal/r5/streets/Split.java#L104-L119)
checks both directions. Adding `oneway:foot=yes` to the example
removed walking permission on both R5 edges but left the reported
times unchanged. The two engines need not link a stop to the same edge.

Use the [same R setup](#reproduce-the-r5r-examples) and uv. From the
checkout, set `VIAFOLD` to the absolute path of the verified **0.1.0**
command. The [test](../scripts/check_r5r_access.R) uses the sample
bundled in r5r 2.5.0 and disposable copies. A live map can differ.

```sh
Rscript --vanilla scripts/check_r5r_access.R "$VIAFOLD"
```

The [map control](../scripts/check_r5r_access.py) verifies the four
input hashes. For every copy, compare object identities, coordinates,
ordered way nodes, relation members and tags. Drop one `conveying` tag
at a time on the five forward escalators. Only one changes the walk
between grid row 11 and `MR`. Check access and egress with the rail
feed alone and with both feeds, at 3.6 km/h. The same results hold
with a 20 or 60 minute walking limit.

| Temporary map | Row 11 to MR | MR to row 11 |
| --- | ---: | ---: |
| Source or unchanged round trip | No walk | 973 s |
| Add `oneway:foot=yes` on that way | No walk | 973 s |
| Remove `conveying` on that way | 972 s | 973 s |
| Reverse `conveying` on that way | 972 s | No walk |

With both feeds, compare **all** cells including missing results on
the source, round trip, explicit foot restriction and removal. The
first three agree within each engine. Removal changed 504 Viafold
cells at 08:10 and 1,103, 1,132 and 1,140 at the three 14:00 ranks.
Those 3,879 changes account for every disagreement across 6,022,116
transit cells. All 1,505,529 walk-only cells stayed unchanged. R5
returned the same results on all four copies. The reverse-direction
control in the table tests the station walks only.

This isolates one map decision on that snapshot. Keep the published
direction unless independent evidence supports another entrance or
connection. Check the [synthetic example](stations.md#keep-a-connected-entrance-or-exit)
before changing a general linking rule. Map data ©
[OpenStreetMap contributors](https://www.openstreetmap.org/copyright)
under the ODbL. The control copies stay outside this repository.

### Differences that affect accessibility

For each origin and percentile, count the grid points with a reported
time of **45 minutes or less**, including the origin if reachable.
Each point has weight one. Apply the cutoff after taking the percentile.
Averaging counts over departure times answers a different question.
See [Conway, Byrd and van Eggermond (2018)](https://doi.org/10.5198/jtlu.2018.1074)
on variation in accessibility and [Higgins et al. (2022)](https://doi.org/10.5198/jtlu.2022.2012)
on how the choice of routing software affects accessibility estimates.

| Porto Alegre | Origins with fewer destinations in Viafold | Largest reduction at one origin |
| --- | ---: | ---: |
| 08:10 p50 | 17 of 1,227 | 36 destinations |
| 14:00 p10 | 24 of 1,227 | 15 destinations |
| 14:00 p50 | 25 of 1,227 | 4 destinations |
| 14:00 p90 | 22 of 1,227 | 9 destinations |

No origin gained destinations. The counts agreed across São Paulo.
Equal counts can hide different destinations, so the script checks
individual pairs as well. These comparisons measure agreement between
two implementations. Establishing accuracy in service would require
independent evidence such as observed trips.

## Replay the preview against OTP

On 30 December 2026 we ran the same `9e12058` command on three
format 7 graphs and compared the results with archived OTP 2.10.0
responses. We also replayed the two [private matrix panels](#sampled-matrices-with-r5r)
against the stored r5r digests, including [longer windows](#additional-window-and-percentile-checks)
and the single-thread repeat. All ordered matrix digests matched.
These private replays provide no new performance measurements.

For journeys, keep 20 minutes per walk, 3.6 km/h, three boardings,
a two-hour horizon and estimates enabled. Use the earliest arrival
for a departure request and the latest start for an arrival deadline.
One [station request](#journeys-through-mapped-stations) exceeded
the horizon in OTP and stays outside its coverage. Compare times
only where both planners returned a feasible result under these filters.

The default column uses no Viafold policy overrides. The adjusted
column uses [the explicit walking, transfer and interpolation settings](accuracy.md#matched-requests-and-coverage)
and a full headway on B. Coverage stayed the same across these settings.
The gaps are median absolute differences at the requested endpoint.
The last column counts gaps over five minutes with the adjusted settings.

| Network | Both | Only Viafold | Only OTP | Neither | Default gap | Adjusted gap | Over 5 min |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A · scheduled | 61 | 1 | 4 | 6 | 316 s | 32 s | 8/61 |
| B · frequencies | 64 | 4 | 4 | 0 | 710 s | 69 s | 15/64 |
| C · stations | 86 | 3 | 0 | 7 | 97.5 s | 30 s | 12/86 |

On B the adjusted policy with the default half-headway wait gave a
341-second gap. Changing only that wait to a full headway brought it
to 69 seconds. This is a sensitivity check on the same requests used
to study the policy. A smaller gap measures closer agreement with OTP.

**Check the deadline directly.** With the adjusted settings, we took
each of the 109 latest starts returned by Viafold and searched forward
from that time, then again one second later. All 109 first searches
met the deadline and none of the later ones did. This checks consistency
within Viafold. We used `route` on all three networks and verified that
`plan` chose the same endpoints on A and B.

## Routing setup

On 28 December 2026 we built `bb26fa3` from a clean Git archive with
Rust 1.97.1 on macOS ARM64, 10 logical CPUs and 24 GiB RAM. The matrix
tests and network A journey tests use the same executable from
`cargo build --locked --release --no-default-features --features http --bin viafold`.
Use the same historical format 7 graphs as the previous comparison.
These graphs predate the optional OSM stair classification. Each
engine loads its own prepared graph. Input street extracts and
projected service calendars match within a pair. The two grids and the
journey requests model synthetic demand. Private inputs stay external.

Process CPU is user plus system time. Elapsed time spans launch to
exit. Peak RSS is the high-water mark of the routing process, including
the R runtime and JVM for r5r or the server JVM for OTP. The driver
runs separately. Graph construction and the calling Python process
are excluded from CPU and RSS. Latency includes the client's wait for
the response. Report medians across fresh processes and the nearest
rank p95 of pooled warm calls. Graph sizes are file sizes in MiB.
These are historical application workloads. For a new comparison,
[match the work and record the differences](migration.md#compare-routing-workloads).

## Sampled matrices with r5r

For an executable comparison on other inputs, use the
[r5r examples](#reproduce-the-r5r-examples) above.

Compare `r5r` 2.5.0 on R 4.6.1 and R5 7.6, with a 3 GiB Java heap
limit, to `viafold stream`. Run four alternating process pairs per
graph. Use two routing threads, walk and transit, 3.6 km/h, at most
20 minutes on foot, three boardings and 120 minutes in total.
Set a one-minute window, one draw per minute, p50 and seed 1729.
Use service seconds 50400, 50700, 51000, 29400, 45300, 65640, 78840,
51000, 50700 and 50400, in that order. The first call loads cold
query state. The remaining nine calls in each process supply warm times.

Normalize each answer to the same ordered square matrix of whole
minutes. Use a separate sentinel for absence, compare every cell, then
replay the distinct departures and verify the same digest. Network A has
one feed and 200 points. Network B has six feeds, frequency service and
40 points.

| Network | Distinct cells | Positive minutes | Zero minutes | Unreachable | Differences |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 280,000 | 231,551 | 1,022 | 47,427 | 0 |
| B | 11,200 | 10,402 | 252 | 546 | 0 |

| Network and engine | Graph MiB | CPU s | Elapsed s | Peak MiB | Warm p50 / p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A · r5r | 247.0 | 13.602 | 6.004 | 1,597.2 | 432.0 / 478.6 |
| A · Viafold | 50.0 | 1.083 | 0.591 | 87.7 | 52.2 / 55.4 |
| B · r5r | 691.8 | 29.848 | 14.258 | 3,078.5 | 1,147.9 / 1,250.4 |
| B · Viafold | 168.3 | 1.636 | 0.920 | 282.6 | 81.2 / 97.8 |

The four process pairs agreed on all 416,000 cells per pair including
repeats. This result applies to this sample policy and precision.
It says nothing about second-level transfers, other percentiles,
different seeds or an arrival deadline.

### Startup and first matrix

For the historical matrix study, count each departure once.
Seven departures × (200² + 40²) give 291,200
results, of which 47,973 were unreachable. The timings include repeated
departures. For each network, compute the reduction as
`100 × (1 − Viafold / r5r)` using the process medians above.
CPU time fell by 92.0% on A and 94.5% on B. Peak RSS fell by 94.5%
on A and 90.8% on B. These are separate measures.

The same four runs per engine separate starting the process and opening
the graph from the first matrix. The first two columns are medians.
The last column shows the range of the four within-run medians for
calls 2–10. The pooled warm median above uses all 36 calls directly.

| Network and engine | Startup and load (ms) | First call (ms) | Warm median range (ms) |
| --- | ---: | ---: | ---: |
| A · Viafold | 24.6 | 89.8 | 51.7–53.3 |
| A · r5r | 1,105.3 | 897.8 | 423.3–450.6 |
| B · Viafold | 84.4 | 91.3 | 80.7–83.4 |
| B · r5r | 2,021.8 | 1,703.2 | 1,118.8–1,178.9 |

The driver timed each request through receipt of its output. The R
process normalized the sparse result and wrote a binary file for the
driver to read. Viafold streamed JSON rows through a pipe. The driver
decoded those rows and checked both outputs after timing. This difference
in transport and conversion matters when comparing library calls.

**Sensitivity to repeated times.** On 30 December we reanalysed the
archived calls. Discard the first call per process, then keep the first
warm occurrence of each departure second. Take the median of those
seven calls in each of four processes. The table shows the range of
these four medians. CPU here covers the request only, measured as the
change in routing process CPU time across the call.

| Network and engine | Wall time per matrix (ms) | CPU per matrix (ms) |
| --- | ---: | ---: |
| A · Viafold | 51.7–52.5 | 97.4–98.6 |
| A · r5r | 425.3–451.0 | 883.8–936.3 |
| B · Viafold | 80.7–84.3 | 153.0–159.5 |
| B · r5r | 1,118.8–1,166.2 | 2,224.4–2,304.6 |

These are observed ranges. Four launches on one host do not establish
how much performance will vary across machines or other inputs.

### Additional window and percentile checks

Using the same executable and graphs, keep all walking, journey and
boarding limits fixed. Vary service date, first second, window length,
draws per minute, random seed and percentile order. Run each case on
both grids with two threads. Repeat case 2 with one thread. A uses one
iteration per scheduled minute. B has frequency templates and uses
the requested draws. Keep both weekend dates, including the reference
warning that fewer than one fifth of services ran on those dates.

| Case | Service date | Start (s) | Minutes | Draws / min | Seed | Requested percentiles |
| ---: | --- | ---: | ---: | ---: | ---: | --- |
| 1 | 20270715 | 50400 | 3 | 1 | 1729 | 10, 50, 90 |
| 2 | 20270715 | 50400 | 5 | 3 | 1729 | 5, 25, 50, 75, 95 |
| 3 | 20270717 | 29400 | 10 | 1 | 9141 | 25, 50, 75 |
| 4 | 20270718 | 45300 | 10 | 5 | 42 | 90, 10, 50 |
| 5 | 20270119 | 65640 | 15 | 4 | 0 | 1, 33, 50, 67, 99 |
| 6 | 20270715 | 29400 | 30 | 3 | 1729 | 5, 10, 50, 90, 95 |
| 7 | 20270715 | 50417 | 7 | 3 | 111 | 10, 50, 90 |

Align each matrix by origin, destination and percentile. Treat a
missing R pair and an individual missing percentile as absent. Keep
zero as a separate outcome. Compare ordered integer cells, including
the departure that starts 17 seconds into a minute.

| Network | Distinct cells | Zero minutes | Unreachable | Differences |
| --- | ---: | ---: | ---: | ---: |
| A | 1,080,000 | 3,942 | 182,081 | 0 |
| B | 43,200 | 972 | 2,106 | 0 |

All 1,123,200 distinct cells agreed. The 208,000 repeated cells also
matched the two-thread results in both engines. This comparison checks
outputs only. Its figures exclude the earlier one-minute p50 panel.
It does not cover fare-constrained journeys or accessibility scores.
See [how samples become percentiles](protocol.md#departure-windows).

## Journeys with OpenTripPlanner

Use network A and [the same 72 requests and walking policy](accuracy.md#matched-requests-and-coverage).
Each of three fresh processes per method handles five sequential passes
over IPv4 loopback. Rotate the first method. OTP 2.10.0 sees four Java
processors and a 2 GiB heap limit. Its GTFS GraphQL client requests up
to 15 options over a 30-minute window and retries some walks. Turn off
the shared response cache. Viafold uses one HTTP worker. Request either
up to 15 alternatives at a fixed departure or latest feasible start
with `plan`, or one choice with `route`. Both return leg geometry.
Allow estimates. Select the earliest arrival or latest departure within
the stated limits and check the requested time boundary.

### Coverage and clock differences

| Request | Both | Only OTP | Only Viafold | Neither | Median absolute difference | Over five minutes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 36 departures | 31 | 2 | 0 | 3 | 44 s | 5 |
| 36 deadlines | 30 | 2 | 1 | 3 | 24 s | 3 |
| Total | 61 | 4 | 1 | 6 | 32 s | 8 |

Compare only the requested endpoint among shared successes. Viafold
returned an earlier arrival or a later departure in 28 cases, OTP did
so in 32 and one endpoint was equal. These numbers alone cannot tell
whether a path was physically better. See the [walk replay](accuracy.md#explain-the-eight-gaps-above-five-minutes)
and [coverage investigation](accuracy.md#explain-the-five-journeys-found-by-just-one-planner).
Each method selected identical clocks on every replay. Both Viafold
methods selected the same endpoints.

### Server resources

For warm latency use the final three passes of each process, or 648
observations per method. Warm CPU is the median of those nine 72-query
passes. Calls, filtered candidates and successful queries are counts
per pass. Peak RSS covers the full process.

| Method | HTTP calls | Candidates | Found | Warm CPU s | Warm p50 / p95 ms | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OTP | 79 | 453 | 65 | 4.174 | 35.9 / 74.0 | 1,067.1 |
| Viafold plan | 72 | 289 | 62 | 0.533 | 5.8 / 22.1 | 89.7 |
| Viafold route | 72 | 62 | 62 | 0.296 | 3.3 / 11.7 | 91.5 |

The OTP graph occupied 117.2 MiB and the Viafold graph 50.0 MiB.
Median whole-process CPU and elapsed seconds were 35.47 and 18.86 for
OTP, 2.93 and 3.12 for `plan` and 1.65 and 1.74 for `route`. Search
windows, candidate counts, response schemas and reachability differ.
These numbers describe the cost of the observed workloads. They
cannot establish equal service quality or a speed ratio for equivalent
answers. See the [remaining checks](../ROADMAP.md#conditions-for-adoption).

## Journeys on a network with headways

Built an independent OTP 2.10.0 graph for network B with the same
street extract and six projected feeds as Viafold. Reused the setup
above and the optional walking rules from panel A. Test 36 synthetic
pairs both ways in time, cycling through four service clocks. Reject previously drawn pairs
in either direction on the 40-point grid with a 1.2 km minimum
straight-line separation and seed 310825. Select the earliest arrival
or latest departure among valid results. Turn on estimates. Keep the
reference client's original response limit and retry rule.

### What changes with the wait policy

Viafold `304ef32` found journeys for the same 68 requests under both [wait policies](protocol.md#frequency-waits),
including four requests without a qualifying OTP result. OTP found
68 as well, including four others. Together they covered all
72 requests. Compare the requested
endpoint only when both found a journey.

| Request | Both | Only OTP | Only Viafold | Half headway, median absolute gap | Full headway, median absolute gap | Gaps over five minutes, half → full |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 36 departures | 33 | 2 | 1 | 264 s | 38 s | 14 → 2 |
| 36 deadlines | 31 | 2 | 3 | 473 s | 194 s | 25 → 13 |
| Total | 64 | 4 | 4 | 341 s | 69 s | 39 → 15 |

The absolute gap narrowed on 59, grew on two and stayed equal on
three. The two planners used the same sequence of line IDs on 44
shared journeys with a half headway and 49 with a full headway.
Compare [the underlying rides and deadline replays](accuracy.md#separate-headway-assumptions-from-deadline-search).
On network A the switch changed none of the 72 selected results.

### Server costs on network B

Use the same three processes per method, five passes and warm
aggregation as panel A. The original comparison used `737cdb3`.
A separate replay ran `304ef32` with a full headway. Checked the
selected endpoints of every pass against the respective policy.
For a given policy `plan` and `route` agreed on all selected clocks.

| Method | HTTP calls | Candidates | Warm CPU s | Warm p50 / p95 ms | Peak MiB | Total CPU / elapsed s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OTP | 74 | 836 | 10.823 | 81.9 / 166.1 | 1,922.2 | 81.19 / 42.39 |
| Original plan | 72 | 356 | 2.328 | 30.4 / 64.2 | 271.2 | 11.82 / 12.18 |
| Original route | 72 | 68 | 0.940 | 11.9 / 31.3 | 269.5 | 4.88 / 5.01 |
| Full headway plan | 72 | 368 | 2.504 | 31.6 / 66.7 | 274.0 | 12.76 / 13.15 |
| Full headway route | 72 | 68 | 1.004 | 12.5 / 32.6 | 270.2 | 5.15 / 5.29 |

OTP stored 275.9 MiB and Viafold 168.3 MiB. Search windows, candidate
counts, response fields and feasible paths differ. Compare these as
server workloads. Quality and equivalent-work targets remain open.

A second experiment rotated only `route` across three builds or settings
on that same Viafold graph, using the same repetition counts. All 72
selected outcomes matched between the original and new default.
The new default consumed 4.5% more warm CPU in this run.

| Route | Warm CPU s | Warm p50 / p95 ms | Peak MiB | Total CPU / elapsed s |
| --- | ---: | ---: | ---: | ---: |
| Original | 0.965 | 12.2 / 32.0 | 270.1 | 5.05 / 5.21 |
| New default | 1.008 | 12.5 / 34.3 | 271.4 | 5.22 / 5.37 |
| Full headway | 1.029 | 12.7 / 33.0 | 270.3 | 5.24 / 5.39 |

### Timing only requests solved by both planners

A fast empty response can lower the median. We joined the historical
request IDs before filtering for a journey in both engines. For each
engine, keep the last three passes in each of three processes, including
the cost of retries. Use the same nearest-rank p95 as above.
The first column of times includes all 648 warm observations per engine
on each network. The last column uses 549 on A and 576 on B.

| Network and method | All requests, p50 / p95 (ms) | Shared successes, p50 / p95 (ms) |
| --- | ---: | ---: |
| A · Viafold plan | 5.77 / 22.08 | 8.27 / 21.61 |
| A · OTP | 35.90 / 73.98 | 36.05 / 62.40 |
| B · Viafold plan, half headway | 30.38 / 64.20 | 30.99 / 66.14 |
| B · Viafold plan, full headway | 31.57 / 66.65 | 31.84 / 66.36 |
| B · OTP | 81.93 / 166.08 | 83.01 / 157.39 |

The full-headway replay on B ran separately from OTP. Filtering removes
the effect of answering different sets of requests, but the window,
candidate count and selected itinerary may still differ. The coverage
tables above retain every request, including those neither planner solved.

## Journeys through mapped stations

Panel C uses an original, single-feed calendar with directed station
pathways on January 19, 2027. Both builds used the same street extract
and GTFS archive. Use Viafold `a6cd309` and a fresh OTP 2.10.0 graph
with Java 25. Submit 48 synthetic pairs in both time directions at 47
distinct service clocks. Allow estimates, up to three rides, a speed
of 1 m/s and 20 minutes per walk. Keep the two-hour trip limit anchored
to the **request** and use the same OTP candidate count and 30-minute
search window as on A. This is a feasibility comparison. No build
or server timing is inferred from this run.

| Request | Both | Only OTP | Only Viafold | Neither | Default median gap | Adjusted median gap | Gaps over five minutes, default → adjusted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 48 departures | 45 | 0 | 0 | 3 | 54 s | 30 s | 11 → 9 |
| 48 deadlines | 41 | 0 | 3 | 4 | 107 s | 33 s | 8 → 3 |
| Total | 86 | 0 | 3 | 7 | 97.5 s | 30 s | 19 → 12 |

Gaps are absolute differences at the requested end of each journey.
The adjusted policy uses equal-stop interpolation, no initial boarding
margin, 120 seconds of transfer slack, 120 seconds at dedicated metro
links and intersection costs. Coverage stayed fixed. All **44**
selected Viafold deadline starts met the deadline on forward replay.
None did when starting one second later. This held under both policies.

An independent check of 163 OTP, 170 default and 167 adjusted rides
found all 500 scheduled rides consistent with the source trip, service,
call order, permissions and endpoint clocks. See the [walk replay and
horizon check](accuracy.md#check-the-request-horizon) for the residual
differences. This panel has no projected service dates.

### Separate the passenger margin from a published minimum

A second replay changed only the [placement of transfer slack](accuracy.md#when-does-the-transfer-margin-start).
Use the adjusted policy on A and C and the full interval on B.
Each comparison keeps its original 30-minute reference window.
Each Viafold request returned the same complete reply when the
default mode was omitted or set explicitly to `after_walk`.

| Network | Requests | Found in Viafold, both modes | Shared with OTP | Median gap, both modes | Over five minutes, after walk → after minimum |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 72 | 62 | 61 | 32 s | 8 → 8 |
| B | 72 | 68 | 64 | 69 s | 15 → 15 |
| C | 96 | 89 | 86 | 30 s | 12 → 8 |

Changing the mode left all responses on A and B intact. Among
86 common successes on C, nine endpoint gaps narrowed and none
widened. All 109 selected deadline starts across the three panels
met their deadlines on forward replay and missed one second later.
The [source audit](accuracy.md#audit-the-vehicles-in-a-reply)
reported no mismatches in 389 rides. These results concern static
queries with a 120-second passenger margin. A closer result does
not establish which margin a passenger needs.

### Compare station walking times

Replay the [three panels](#separate-the-passenger-margin-from-a-published-minimum)
with `after_minimum`. Change only the [station clock](stations.md#choose-how-station-walks-are-timed)
on each request. Use the same OTP 2.10.0 replies, the original graphs
on A and B, and rebuild C from the same feed and streets in format 8.
A and B returned identical responses in all three modes. C found
89 of 96 journeys, with 86 in common, under each setting.

| Station clock on C | Median absolute gap | Over 300 s | Closer than default | Further from OTP |
| --- | ---: | ---: | ---: | ---: |
| `per_step` | 30 s | 8 | — | — |
| `walk_speed` | 7.5 s | 7 | 60 | 13 |
| `otp` | 7 s | 7 | 58 | 13 |

In the last row the median was 8 seconds over 45 departure searches
and 5 seconds over 41 deadline searches. Each optional model passed
109 forward deadline checks across all panels, including a failed
probe one second later. The source audit reported no mismatches
among 389 rides per model. The two sets of seven large differences
are not identical. [Examine walks and boarding cutoffs](accuracy.md#compare-a-pathway-clock-with-a-complete-journey)
before choosing a passenger policy.

For an independent edge check, repeat the 96 requests on C at 0.75,
1, 1.25, 1.5 and 2 m/s. For every returned station step, look up
the original GTFS row and determine its direction from the endpoints.
Use the [station element coordinates](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/transit/model/site/StationElement.java#L90-L104)
and [pathway construction rule](https://github.com/opentripplanner/OpenTripPlanner/blob/v2.10.0/application/src/main/java/org/opentripplanner/graph_builder/module/AddTransitEntitiesToGraph.java#L185-L214).
Pass the resulting distance, signed count and published traversal time
to the release JAR's `PathwayEdge.createPathwayEdge`. Traverse once
from a new walking state at the requested speed, then compare
`getElapsedTimeMilliseconds()` with `duration_ms`.

The 445 successful journeys used 6,454 station steps across 576
distinct directed pathways. All elapsed times matched. Repeated
pathways count each time. This tests the chosen edges, excluding
lifts, street linkage, path selection and generalized cost. Separate
[synthetic tests](../tests/stations/timing.rs) cover published lift times,
level spans, signed stairs, reloaded graphs and zero-time steps.

### Compare exact entrances

Keep the same inputs, `after_minimum` and the `otp` pathway clock
as in [the station replay](#compare-station-walking-times). Change
only [the entrance policy](stations.md#start-at-a-known-entrance).
All 192 endpoints on C lie exactly at published doors. This panel
tests that specific use case. It cannot predict how often an address
or a phone location will qualify.

| C, shared journeys | Count | Exact requested clock, street → entrance | Median absolute gap | Absolute gap over 300 s |
| --- | ---: | ---: | ---: | ---: |
| Departures | 45 | 0 → 19 | 8 → 7 s | 5 → 5 |
| Deadlines | 41 | 2 → 33 | 5 → 0 s | 2 → 1 |
| Total | 86 | 2 → 52 | 7 → 0 s | 7 → 6 |

Coverage stayed at 86 shared journeys, three Viafold-only journeys
and seven with neither answer inside the request horizon. Absolute
gaps fell on 56 journeys, stayed equal on 15 and rose on 15 by up to
12 seconds. The nearest-rank p95 fell from 591 to 540 seconds. The
largest gap grew from 1,797 to 1,800 seconds. An equal requested clock
does not imply an identical path or equal times at both ends.

All 144 responses on A and B stayed byte-identical. Across all three
panels, [vehicle checks](accuracy.md#audit-the-vehicles-in-a-reply)
found no discrepancies in 389 rides. All 109 selected deadline starts
worked on forward replay and failed one second later. See the
[street and station controls](accuracy.md#isolate-the-entrance-and-the-street)
and [resource measurements](measurements.md#measure-entrance-walks).

### Separate a change in Viafold from an OTP clock gap

For each request, keep three records. The regression check compares
the complete responses from two Viafold revisions. The external
comparison uses the archived OTP result, first checking coverage and
the clock requested by the caller. Report the other end separately.
On a deadline compare departures. On a departure query compare arrivals.

On 29 December 2026 replay 72 requests on A, 72 on B and 96 on C
with `after_minimum`, `otp` pathway timing and exact entrances on C
only. Keep the [other settings](#compare-exact-entrances) fixed.
All 240 Viafold responses on `10ad920` and `4524d02` matched each
other. Against the stored OTP journeys the results were as follows.

| Network | Both returned a journey | Equal requested clock | Median absolute gap | Maximum absolute gap |
| --- | ---: | ---: | ---: | ---: |
| A | 61 | 1 | 32 s | 1,171 s |
| B | 64 | 0 | 69 s | 958 s |
| C | 86 | 52 | 0 s | 1,800 s |

A deadline on A shows why these comparisons must stay separate.
Use the same first boarding as time zero. All three journeys board
the same two vehicles and leave the last vehicle at +1,800 s.

| Result | Access | Departure | Exit walk | Arrival |
| --- | ---: | ---: | ---: | ---: |
| Viafold before the [endpoint correction](measurements.md#time-a-walk-at-an-exact-endpoint) | 739 s | −739 s | 33 s | +1,833 s |
| Viafold `4524d02` | 740 s | −740 s | 33 s | +1,833 s |
| Archived OTP | 710 s | −710 s | 2 s | +1,802 s |

Viafold moved its own departure one second earlier. Its gap to OTP
increased from 29 to 30 seconds. The arrival gap stayed at 31 seconds.
Viafold changed stops between buses and walked for 146 seconds.
OTP waited at a common stop. Neither transfer changed the clock of
the final alighting. Viafold charged a 30,686 ms connector from the
street to the destination. The recorded OTP itinerary alone cannot
establish how its street link was charged.

### Compare ordinary addresses near stations

Use Viafold `f100202` and the same OTP 2.10.0 graph, policies, clocks
and [48 pairs on C](#journeys-through-mapped-stations). For every endpoint
choose a distinct OSM node with both a street and a house number. Use
the same replacement on both clock directions. No input is a GTFS
entrance. These are synthetic pairs using map data, with no passenger
observations. Map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright).
Ask for up to 15 itineraries. If no eligible candidate remains and
an otherwise eligible transit candidate had a walk over 20 minutes,
retry once with OTP walk reluctance set to 8. Keep the same limits.

To repeat the selection, number the endpoints from zero, alternating
origin and destination. For index `i`, use the angle `i × π × (3 − √5)`
and radius `180 + ((149 × i + 23) mod 480)` metres. Project east by
radius times cosine and north by radius times sine. Convert using
111,195 m per degree and the cosine of the original latitude. Group addresses into
0.01° tiles by flooring each coordinate times 100. Search the original
tile and two neighbours in every direction (5 × 5). Among address points
100–1,200 m from the original, skip previously selected coordinates
and take the point closest to the projection. For each distance use a local plane
at the first point, round to centimetres and break ties by OSM node
ID. The resulting displacements ranged from 109 to 1,084 m with a
median of 439 m.

| Request | Both | Only OTP | Only Viafold | Neither | Median absolute gap | p95 | Above 300 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 48 departures | 41 | 0 | 2 | 5 | 13 s | 120 s | 2 |
| 48 deadlines | 38 | 0 | 4 | 6 | 21 s | 605 s | 2 |
| Total | 79 | 0 | 6 | 11 | 16 s | 317 s | 4 |

The last three columns use shared journeys and nearest-rank p95.
Changing only `exact_entrances` left every reply unchanged. All 154
rides matched the source timetable. All 1,098 directed station steps
occurred in the OTP graph. This check compares endpoint pairs, which
can have parallel edges. Both [platform lookups](protocol.md#walk-to-or-from-stops)
agreed with the two outdoor legs on all 85 journeys. For each of the
42 deadline results, departures one second earlier and at the selected
second met the deadline. Departing one second later failed.

See the [clock and coverage controls](accuracy.md#trace-ordinary-street-endpoints)
for the four large gaps and six one-sided results, including two cases where asking
OTP for a longer search window changed which journeys were available.

### Check the order of entrance linking

Repeat the two panels on C with the same feeds, OSM extract, policies
and Viafold replies. The default rebuild of OpenTripPlanner 2.10.0
reproduced both endpoint clocks or the absence of a journey on all
192 requests. Count the requested clock as in [the entrance panel](#compare-exact-entrances).
Only shared journeys enter the exact counts, median and nearest-rank p95.
All gaps are absolute. No row had an OTP-only journey.

| Points | OTP build | Both | Only Viafold | Neither | Exact | Median | p95 | Above 300 s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Entrances | Official defaults | 86 | 3 | 7 | 52 | 0 s | 540 s | 6 |
| Entrances | Zero size limits | 87 | 2 | 7 | 59 | 0 s | 40 s | 3 |
| Entrances | Diagnostic relinking | 88 | 1 | 7 | 61 | 0 s | 35 s | 1 |
| Addresses | Official defaults | 79 | 6 | 11 | 1 | 16 s | 317 s | 4 |
| Addresses | Zero size limits | 77 | 8 | 11 | 1 | 15 s | 297 s | 3 |
| Addresses | Diagnostic relinking | 79 | 6 | 11 | 1 | 15 s | 317 s | 4 |

For the first control use the official build and set
`islandPruning.islandWithStopsMaxSize` and
`islandPruning.islandWithoutStopsMaxSize` to zero. All 347 entrances
kept the same street endpoints. Two shared address journeys disappeared.
One new gap at an entrance exceeded five minutes.

For the second control restore both defaults. In a **modified copy of
OTP**, immediately after [reconnecting stops](accuracy.md#link-the-door-after-island-removal)
and before generating transfers, visit each previously linked entrance.
If every street endpoint lacks both incoming and outgoing walkable
street edges, remove its old street links in both directions. Run the
original permanent bidirectional walk linker on that entrance again.
Do not change walking weights or times.

This reconnected all 13 isolated doors. The other 334 kept their
endpoints, including 329 with two-way walking access, two with incoming
access only and three without a link. The remaining large entrance gap
depends on [the selected street walk](accuracy.md#account-for-the-connected-walk).
The diagnostic builds isolate a cause on this extract. Use the official
rows when reporting comparisons with OTP.

### Vehicle evidence across three networks

For a separate [source audit](accuracy.md#audit-the-vehicles-in-a-reply)
with the same Viafold executable, use 48 pairs in both directions
per graph, then repeat with a second policy. On A and C compare the
default and adjusted settings above. On B compare the two headway
assumptions with the adjusted settings. Repeat results contribute to
the counts. A and B have projected calendars.

| Network | Replies | Selected journeys | Scheduled rides | Headway estimates | Mismatches |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 192 | 170 | 318 | 0 | 0 |
| B | 192 | 184 | 37 | 274 | 0 |
| C | 192 | 178 | 337 | 0 | 0 |

On A, 224 endpoint clocks were missing. The checker reconstructed
121 by counting hops and checked the other 103 against their time
bounds. A missing source clock remains an estimate.

## Stop and line inventories

This separate check uses the catalogue introduced after `caef5b3`
with `cargo build --locked --release --no-default-features --bin viafold`.
Use three format 7 graph inputs, eight GTFS archives in total.
A and B cover the projected schedules above with the stair-aware
builder. C includes station pathways.
Read the original ZIP tables with a separate Python 3.13 CSV and
calendar implementation. Preserve feed scope, trim unquoted ID
whitespace, sort calls by sequence, check clocks and apply calendar
exceptions. Test one service date per network. Keep the graph's
standard access profile. Count each frequency template once.

| Network | Locations | Without positions | Lines | Locations with service | Lines with service | Scheduled trips on date | Templates on date |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 2,900 | 0 | 114 | 2,697 | 111 | 17,828 | 0 |
| B | 23,213 | 0 | 747 | 14,829 | 708 | 45,060 | 38,416 |
| C | 10,320 | 579 | 367 | 7,272 | 176 | 16,681 | 0 |

A raw count of `trips.txt` overstates B's retained service. Two
lines had no calls for any trip. Across all dates, 131 trips had no
calls and 2,711 had a hop with a negative duration. Of these, four
and 612 respectively belonged to the tested day. Independently
counted exclusions agreed with `info.dropped_trips` for every feed.
Two unquoted stop IDs contained trailing space. No clocks were
repaired or discarded solely to improve agreement.

Page the catalogue at 257 locations or 37 lines, then change page
sizes for the filtered scans. Across 615 responses, every compared
set and count matched after accounting for these import rules.
Check all location IDs, names, coordinates, route IDs, short and long
names, types, scheduled and frequency counts and dated example-trip
membership. Compare dated boarding and alighting locations, text and
box filters, and both directions of the stop-to-line lookup for a
sample of 109 lines. The independent radius calculation agreed on
4,484 selected stops and their order. Maximum distance difference
was below one micrometre.

These are inventory checks on fixed snapshots. They establish
neither street reachability nor a guarantee that a given connection
is possible. Reproduce the boundary cases with
`cargo test --locked --test catalogue` and
`cargo test --locked --lib catalogue`.
