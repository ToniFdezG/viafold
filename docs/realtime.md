# GTFS Realtime

Apply a complete local protobuf snapshot to a dated GTFS schedule. Matrices,
contours, accessibility, trip inspection and detailed journeys use the
same timetable. A cancelled trip disappears on that date. A prediction
changes the effective event clock. An alert is evidence to display.

## Run the example

From a checkout, with `viafold` on `PATH`, build a disposable network and
use the [synthetic feed](../scripts/make_updates.py). Its timestamps are
archived. The commands intentionally omit an age check.

```sh
D=$(mktemp -d)
mkdir "$D/input"
cp tests/fixtures/grid.osm.pbf tests/fixtures/fixture.zip "$D/input/"
viafold build "$D/input" "$D/example.viafold"
cp tests/fixtures/delayed.pb "$D/live.pb"
viafold stream "$D/example.viafold" --updates fixture 20260715 "$D/live.pb" <<'REQUESTS'
{"op":"info"}
{"op":"alerts"}
{"op":"timetable","date":20260715,"feed":"fixture","trip":"T2"}
{"op":"route","date":20260715,"at_s":28500,"origin":[-77.05,38.9],"destination":[-77.03,38.91],"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2},"allow_estimates":true}
{"op":"refresh"}
REQUESTS
```

Trip T2 now departs at 08:17 instead of 08:15. The second ride ends at
08:32. The final one-second walk makes `arrival_s` equal to 30721.
The alert has Spanish and English headers. The cancellation for the
following day is counted under `other_dates`.

In Python, pass the path to the saved graph and the current file.

```python
from pathlib import Path
import viafold

def inspect_updates(graph: Path, snapshot: Path) -> None:
    with viafold.Network(graph, updates=[("fixture", 20260715, snapshot)]) as net:
        print(net.info()["snapshots"])
        print(net.alerts())
        print(net.timetable(date=20260715, feed="fixture", trip="T2"))
        # After the operator replaces the local file, reload all sources.
        print(net.refresh())
```

In Rust, call [`Engine::with_realtime`](../src/realtime/mod.rs) on the
static engine. Supply the namespace, service date, uncompressed bytes
and optionally `Freshness { as_of_s, max_age_s }` in Unix seconds and
seconds of permitted age. The returned engine can coexist with the
original. Use `snapshots()` and `alerts()` to inspect the revision.
Freshness in this Rust call is checked at creation. Long-running hosts
should also enforce age when admitting requests.

## Operate a local service

```sh
viafold serve "$GRAPH" --updates "$FEED" "$SERVICE_DATE" "$SNAPSHOT" \
    --max-age-s 90 --refresh-s 15 --workers 2
```

With [multiple graphs](graphs.md#replace-a-graph-or-update-a-timetable)
use each manifest entry's own `updates` and `max_age_s`. The timer
checks the configured paths for resident graphs only.

1. Acquire and validate files outside Viafold. Match the static timetable
   revision and service day to the provider. Keep credentials outside
   arguments and logs. Write a complete file next to the current file,
   close it and replace it atomically. Use a private operator directory.
2. Start `serve`, `stream` or `export` with one `--updates FEED YYYYMMDD FILE`
   per unique pair of namespace and date, at most 32. Use the feed key
   printed by `info`. The server reads local files only. It never follows
   an alert URL or fetches a network resource.
3. For live service, set `--max-age-s` to your freshness budget. It is
   inclusive. The header must have a timestamp. The header and supplied
   trip timestamps for this date must be current and cannot be in the
   future. Without this option, archived snapshots remain usable.
   [Check readiness](http.md#check-readiness) against the same age
   limit without taking a worker or disclosing the feed identity.
4. The HTTP timer accepts 1 to 86,400 seconds. The command-line stream
   exposes `{"op":"refresh"}` to a local operator only. A successful reload
   reports the snapshot list. HTTP callers can request `{"op":"alerts"}`
   and inspect `GET /v1/info`. They cannot change sources or force a reload.
5. On each change all sources are validated against the base schedule
   before one reference swap. A request keeps its original revision for
   the complete response. An unchanged batch keeps the warm caches.
   The inventory includes the SHA-256 of each source, timestamps, optional
   producer `feed_version` and counters. Check the version externally
   against your own static dataset manifest.

If one file fails or a source header time regresses, the previous
revision stays active. An expired revision returns an error on the stream
and 503 on HTTP until a fresh batch replaces it. An empty full dataset
restores scheduled service for its scope. A failed initial load stops
startup. When multiple files must describe a common instant, coordinate
publication upstream. Atomic activation alone cannot align provider clocks.

### Exercise expiry on a disposable service

With the [synthetic feed](../scripts/make_updates.py), give both
the header and the cancelled trip in `cancel.pb` a current Unix
timestamp. Keep the fixture service date. Use
`--max-age-s 4 --refresh-s 1`. Run on a disposable graph with four
workers. Replace the update with invalid bytes and wait for a failed
refresh. While the last good batch is current, both probes should
succeed. After expiry only `/healthz` should return 200. Check that
`/readyz` and `/v1/info` both return 503. Replace the file atomically
with a new timestamp and verify readiness and the cancellation again.

Before replacement, after failure, after expiry and after recovery,
distribute 256 calls to each probe over
32 clients, then read one inventory. Check the bodies, status codes,
`no-store` and the absence of input details in server messages.
Poll for changes between stages. The age limit is inclusive and a
replacement only takes effect after a successful refresh.

## Meaning of a prediction

- Versions 1.0 and 2.0 of `FULL_DATASET` are accepted. A missing
  `start_date` uses the operator's service date. A different explicit
  date is counted and ignored. Only scheduled, active static trips with
  a unique `trip_id` in that namespace are updated. Provided route,
  direction and scheduled start must agree.
- Ordered stop changes use the original `stop_sequence`, including zero
  and nonconsecutive values. A unique `stop_id` works too. A loop with a
  repeated stop needs its sequence. When both are present they must agree.
- Absolute Unix times take precedence over signed delays. Conversion uses
  local noon minus 12 hours in the agency's IANA zone, including on
  daylight-saving transition days. Resulting clocks must remain monotone
  within the vehicle and in the interval 00:00:00 through 47:59:59.
- A trip delay propagates until a stop prediction supersedes it.
  When only one event is supplied, use its delay for both events and
  preserve scheduled dwell. With both, keep each clock and propagate
  the departure offset. `SKIPPED` disables pickup and drop-off while
  carrying the delay. `NO_DATA` restores the static clock until the
  next prediction. `CANCELED` and `DELETED` suppress the dated trip.
- Detailed search treats predicted events as estimated. Set
  `allow_estimates` to accept such journeys. Inspect `realtime` on the
  relevant event in the evidence. Matrices use updated clocks directly.
  Reported uncertainty does not produce a probability distribution.
- Alerts retain selection rules, periods, language variants and cause,
  effect and severity codes. Match them to the feed, period and traveler
  before display. Treat text and URLs as untrusted data. Vehicle
  positions and other entities are counted without changing routes.

## Limits

Each input is bounded to 32 MiB, 100,000 entities, 500,000 stop updates
and 32,768 alert items including periods, selectors and translations.
Combined encoded alerts are limited to 8 MiB. Duplicate entity IDs,
ambiguous trips, unknown scheduled vehicles, differential feeds, added
trips, frequency templates, stop reassignments and unsupported trip
properties fail the batch. Monitor unsupported entities and review feeds
before rollout. The decoder does not validate every optional extension.

See the [official Trip Updates guide](https://gtfs.org/documentation/realtime/feed-entities/trip-updates/),
[reference](https://gtfs.org/documentation/realtime/reference/) and
[best practices](https://gtfs.org/documentation/realtime/realtime-best-practices/).
[Tests](../tests/realtime.rs) compare the actual protobufs to the dated
schedule, including overtaking, skipped stops and service exceptions.
