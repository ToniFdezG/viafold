"""Audit selected transit legs in Viafold route and plan replies against static GTFS.

Read newline-delimited replies from stdin. Emit counts only, without locations,
identifiers or clocks. Use trusted local feeds from the original build.
"""

import argparse
import csv
import datetime as dt
import io
import json
import sys
from collections import Counter, defaultdict
from collections.abc import Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from zipfile import BadZipFile, ZipFile
from zoneinfo import ZoneInfo

Record = dict[str, Any]
Row = dict[str, str]
WEEK = "monday tuesday wednesday thursday friday saturday sunday".split()


def seconds(value: str) -> int:
    """Parse elapsed service time, retaining hours beyond midnight."""
    h, m, s = map(int, value.split(":"))
    if h < 0 or not 0 <= m < 60 or not 0 <= s < 60:
        raise ValueError("invalid service clock")
    return 3600 * h + 60 * m + s


def difference(anchor: dt.date, service: dt.date, zone: ZoneInfo) -> int:
    """GTFS service days are anchored at local noon minus twelve elapsed hours."""

    def noon(day: dt.date) -> dt.datetime:
        return dt.datetime.combine(day, dt.time(12), zone).astimezone(dt.timezone.utc)

    return int((noon(service) - noon(anchor)).total_seconds())


def rows(feed: ZipFile, name: str) -> Iterator[Row]:
    """Stream a CSV table, allowing a single common subdirectory in the zip."""
    members = [p for p in feed.namelist() if p.split("/")[-1] == name + ".txt"]
    if not members:
        return
    (member,) = members
    with feed.open(member) as raw:
        for record in csv.DictReader(
            io.TextIOWrapper(raw, encoding="utf-8-sig", newline="")
        ):
            yield {k: v.strip() for k, v in record.items() if k and v}


@dataclass(frozen=True)
class Endpoint:
    stop: str
    time: int
    missing: bool
    approximate: bool
    conditional: bool
    seated: bool
    interpolation: str | None = None

    def matches(self, call: Row, boarding: bool) -> bool:
        field = "departure_time" if boarding else "arrival_time"
        rule = int(call.get("pickup_type" if boarding else "drop_off_type", "0"))
        return (
            self.stop == call["stop_id"]
            and (self.seated or rule != 1)
            and self.conditional == (rule in (2, 3))
            and self.missing == (field not in call)
            and self.approximate == (call.get("timepoint", "1") != "1")
            and (self.interpolation in ("distance", "equal_stops"))
            == ("arrival_time" not in call and "departure_time" not in call)
        )


@dataclass(frozen=True)
class Ride:
    trip: str
    route: str
    service: str
    day: dt.date
    anchor: dt.date
    offset: int
    board: Endpoint
    alight: Endpoint
    wait: str | None
    previous: str | None


def collect(journey: Record, groups: dict[str, Counter[Ride]]) -> None:
    legs = journey["legs"]
    anchor = dt.date.fromisoformat(journey["clockDate"])
    for i, leg in enumerate(legs):
        if leg["type"] != "transit":
            continue
        feed = leg["trip"]["feed"]
        offset = leg.get("serviceOffsetS", 0)

        def local(key: Record) -> str:
            if key["feed"] != feed or not key["id"]:
                raise ValueError("inconsistent identifier")
            return str(key["id"])

        def endpoint(boarding: bool, seated: bool) -> Endpoint:
            event = leg["quality"]["board" if boarding else "alight"]
            if event["scenario"] or event.get("realtime"):
                raise ValueError("expected static times")
            return Endpoint(
                local(leg["from" if boarding else "to"]["stop"]),
                seconds(leg["departureTime" if boarding else "arrivalTime"]) - offset,
                event["missing"],
                event["approximate"],
                event["conditional"],
                seated,
                event.get("interpolation"),
            )

        previous = None
        if leg["staySeated"]:
            if i == 0 or legs[i - 1]["type"] != "transit":
                raise ValueError("missing through trip")
            previous = local(legs[i - 1]["trip"])
        board = endpoint(True, previous is not None)
        alight = endpoint(
            False, i + 1 < len(legs) and legs[i + 1].get("staySeated", False)
        )
        wait = leg["quality"].get("frequency_wait")
        if (
            wait not in (None, "half_headway", "full_headway")
            or leg["quality"]["expected_wait"] != (wait is not None)
            or alight.time < board.time
            or alight.time - board.time != leg["durationSeconds"]
        ):
            raise ValueError("inconsistent leg")
        groups[feed][
            Ride(
                local(leg["trip"]),
                local(leg["route"]["id"]),
                local(leg["service"]),
                dt.date.fromisoformat(leg["serviceDate"]),
                anchor,
                offset,
                board,
                alight,
                wait,
                previous,
            )
        ] += 1


def active(day: dt.date, week: Row, exception: str | None) -> bool:
    if exception is not None:
        return exception == "1"
    return bool(
        week
        and week["start_date"] <= day.strftime("%Y%m%d") <= week["end_date"]
        and week[WEEK[day.weekday()]] == "1"
    )


def instant(call: Row, event: str) -> int | None:
    other = "arrival_time" if event == "departure_time" else "departure_time"
    stamp = call.get(event) or call.get(other)
    return seconds(stamp) if stamp else None


def bounds(
    calls: list[Row], i: int, event: str, interpolation: str | None
) -> tuple[int, int]:
    """Bound distance interpolation by its anchors. Recompute equal-stop times."""
    t = instant(calls[i], event)
    if t is not None:
        return t, t
    left, right = i, i
    while left > 0 and instant(calls[left], event) is None:
        left -= 1
    while right + 1 < len(calls) and instant(calls[right], event) is None:
        right += 1
    start, end = (
        instant(calls[left], "departure_time"),
        instant(calls[right], "arrival_time"),
    )
    if start is None or end is None or start > end:
        raise ValueError("invalid time anchors")
    if interpolation == "equal_stops":
        estimate = start + (end - start) // (right - left) * (i - left)
        return estimate, estimate
    return start, end


def vehicle(ride: Ride, calls: list[Row], periods: list[Row]) -> str | None:
    """Match both ends to the same vehicle on a loop or frequency template."""
    for i, start in enumerate(calls):
        if (i and ride.board.seated) or not ride.board.matches(start, True):
            continue
        for j in range(i + 1, len(calls)):
            if ride.alight.seated and j != len(calls) - 1:
                continue
            end = calls[j]
            if not ride.alight.matches(end, False):
                continue
            a, b = bounds(calls, i, "departure_time", ride.board.interpolation)
            c, d = bounds(calls, j, "arrival_time", ride.alight.interpolation)
            # Both calls must allow the same offset from the source template.
            low = max(ride.board.time - b, ride.alight.time - d)
            high = min(ride.board.time - a, ride.alight.time - c)
            if low > high:
                continue
            if not periods:
                if ride.wait is None and low <= 0 <= high:
                    return "scheduled"
                continue
            base = instant(calls[0], "departure_time")
            if base is None or ride.previous is not None or ride.alight.seated:
                continue
            for band in periods:
                first, limit = seconds(band["start_time"]), seconds(band["end_time"])
                step = int(band["headway_secs"])
                earliest, latest = max(base + low, first), base + high
                if step <= 0 or earliest > latest:
                    continue
                if band.get("exact_times") == "1":
                    run = earliest + (first - earliest) % step
                    if ride.wait is None and run <= latest and run < limit:
                        return "exact_frequency"
                elif ride.wait == "half_headway":
                    if max(earliest, first + step // 2) <= min(limit, latest):
                        return "headway_estimate"
                elif ride.wait == "full_headway" and earliest < limit:
                    return "headway_estimate"
    return None


def compare(feed: ZipFile, wanted: Counter[Ride], totals: Counter[str]) -> None:
    """Keep calls only for selected trip IDs, once per feed."""
    (name,) = {r["agency_timezone"] for r in rows(feed, "agency")}
    zone = ZoneInfo(name)
    ids = {ride.trip for ride in wanted}
    services = {ride.service for ride in wanted}
    trips = {t["trip_id"]: t for t in rows(feed, "trips") if t["trip_id"] in ids}
    weeks = {
        r["service_id"]: r
        for r in rows(feed, "calendar")
        if r["service_id"] in services
    }
    exceptions = {
        (r["service_id"], dt.date.fromisoformat(r["date"])): r["exception_type"]
        for r in rows(feed, "calendar_dates")
        if r["service_id"] in services
    }
    linked = {
        (r["from_trip_id"], r["to_trip_id"])
        for r in rows(feed, "transfers")
        if r.get("transfer_type") == "4" and r.get("to_trip_id") in ids
    }
    calls: dict[str, list[Row]] = defaultdict(list)
    periods: dict[str, list[Row]] = defaultdict(list)
    for table, index in (("stop_times", calls), ("frequencies", periods)):
        for row in rows(feed, table):
            if row["trip_id"] in ids:
                index[row["trip_id"]].append(row)
    for sequence in calls.values():
        sequence.sort(key=lambda c: int(c["stop_sequence"]))
        if len({int(c["stop_sequence"]) for c in sequence}) != len(sequence):
            raise ValueError("ambiguous call sequence")
    for ride, count in wanted.items():
        trip = trips.get(ride.trip, {})
        key = ride.service, ride.day
        if trip.get("route_id") != ride.route or trip.get("service_id") != ride.service:
            error = "identity"
        elif not active(ride.day, weeks.get(ride.service, {}), exceptions.get(key)):
            error = "calendar"
        elif difference(ride.anchor, ride.day, zone) != ride.offset:
            error = "day_offset"
        elif ride.previous is not None and (ride.previous, ride.trip) not in linked:
            error = "continuation"
        else:
            kind = vehicle(ride, calls[ride.trip], periods[ride.trip])
            if kind:
                totals[kind] += count
                for end in (ride.board, ride.alight):
                    if end.missing:
                        totals[end.interpolation or "copied"] += count
                continue
            error = "calls_or_clocks"
        totals["mismatches"] += count
        totals["wrong_" + error] += count


def audit(directory: Path, responses: Iterable[str]) -> Counter[str]:
    """Audit the vehicle evidence. A journey without transit supplies no rides."""
    groups: dict[str, Counter[Ride]] = defaultdict(Counter)
    totals: Counter[str] = Counter(mismatches=0)
    for line in responses:
        record = json.loads(line)
        if record["type"] == "route":
            items = [] if record["candidate"] is None else [record["candidate"]]
        elif record["type"] == "plan":
            items = record["candidates"]
        else:
            raise ValueError("expected route or plan response")
        totals["responses"] += 1
        totals["journeys"] += len(items)
        for candidate in items:
            collect(candidate["journey"], groups)

    totals["rides"] = sum(group.total() for group in groups.values())
    if not totals["rides"]:
        raise ValueError("no transit legs")
    seen: set[str] = set()
    for path in directory.glob("*.zip"):
        if not path.name.endswith(".zip"):
            continue
        with ZipFile(path) as feed:
            name = next(rows(feed, "feed_info"), {}).get("feed_id", path.stem)
            if name in seen:
                raise ValueError("ambiguous feed name")
            seen.add(name)
            if name in groups:
                compare(feed, groups.pop(name), totals)
    if groups:
        raise ValueError("missing source archive")
    return totals


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "directory", type=Path, help="directory with the original GTFS ZIP files"
    )
    args = parser.parse_args()
    try:
        counts = audit(args.directory, sys.stdin)
    except (
        OSError,
        ValueError,
        TypeError,
        KeyError,
        AttributeError,
        BadZipFile,
        csv.Error,
        OverflowError,
        RuntimeError,
        EOFError,
    ):
        print(
            "Audit incomplete. Check the original static GTFS and route or plan replies.",
            file=sys.stderr,
        )
        return 2
    print(json.dumps(counts, sort_keys=True))
    return int(counts["mismatches"] > 0)


if __name__ == "__main__":
    sys.exit(main())
