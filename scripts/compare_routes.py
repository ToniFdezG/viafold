"""Replay synthetic journey requests against two Viafold releases on macOS or Linux.

Require identical output by default. Use --compare-coverage to measure changes
to journey selection or the requested end of each journey. Omit real locations,
individual timings, raw responses and their hashes from the aggregate report.
"""

import argparse
import datetime
import hashlib
import json
import math
import os
import statistics
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any

Record = dict[str, Any]


def clock(seconds: int) -> str:
    minutes, s = divmod(seconds, 60)
    h, m = divmod(minutes, 60)
    return f"{h:02d}:{m:02d}:{s:02d}"


def seconds(value: str) -> int:
    h, m, s = map(int, value.split(":"))
    result = h * 3600 + m * 60 + s
    if result < 0 or clock(result) != value:
        raise ValueError("invalid journey clock")
    return result


@dataclass(frozen=True)
class Case:
    day: datetime.date
    at: int
    reverse: bool
    origin: list[float]
    destination: list[float]
    mode: str = "transit"
    walk_intersections: bool = False

    @classmethod
    def parse(cls, row: Record) -> "Case":
        required = {"date", "at_s", "arrive_by", "origin", "destination"}
        if (
            not isinstance(row, dict)
            or set(row) - {"mode", "walk_intersections"} != required
        ):
            raise ValueError("expected date, at_s, arrive_by, origin and destination")
        mode = row.get("mode", "transit")
        turns = row.get("walk_intersections", False)
        if mode not in ("walk", "bike", "drive", "transit"):
            raise ValueError("invalid mode")
        if type(turns) is not bool or (turns and mode not in ("walk", "transit")):
            raise ValueError("walk_intersections requires a walk or transit request")
        if type(row["arrive_by"]) is not bool or type(row["at_s"]) is not int:
            raise ValueError("expected a boolean direction and integer clock")
        if not 0 <= row["at_s"] < 86_400:
            raise ValueError("only same-day service clocks are supported")
        points = [row["origin"], row["destination"]]
        for point in points:
            if (
                not isinstance(point, list)
                or len(point) != 2
                or not all(
                    type(x) in (float, int) and -bound <= x <= bound
                    for x, bound in zip(point, (180, 90), strict=True)
                )
            ):
                raise ValueError("expected a longitude and latitude")
        return cls(
            datetime.date.fromisoformat(row["date"]),
            row["at_s"],
            row["arrive_by"],
            points[0],
            points[1],
            mode,
            turns,
        )

    def encode(self, *, prefer_less_walking: bool = False) -> bytes:
        q: Record = {
            "op": "route",
            "origin": self.origin,
            "destination": self.destination,
            "date": int(self.day.strftime("%Y%m%d")),
            "at_s": self.at,
            "arrive_by": self.reverse,
            "allow_estimates": True,
            "limits": {
                "threads": 1,
                "rides": 3,
                "walk_minutes": 20,
                "walk_kmh": 3.6,
                "trip_minutes": 120,
            },
            "policy": {"board_slack_s": 0, "transfer_slack_s": 0},
        }
        if self.mode != "transit":
            q["mode"] = self.mode
        if prefer_less_walking:
            if self.mode != "transit":
                raise ValueError("walking ties require transit cases")
            q["policy"]["prefer_less_walking"] = True
        if self.walk_intersections:
            q["policy"]["walk_intersections"] = True
        return json.dumps(q, separators=(",", ":")).encode() + b"\n"


@dataclass(frozen=True)
class JourneyTimes:
    departure: int
    arrival: int
    boardings: int
    walking: int
    waiting: int
    estimated: bool


@dataclass(frozen=True)
class Answer:
    fingerprint: bytes
    endpoint: int | None
    legs: int = 0
    shapes: int = 0
    times: JourneyTimes | None = None


def answer(line: bytes, case: Case) -> Answer:
    record = json.loads(line)
    if (
        not isinstance(record, dict)
        or record.get("type") != "route"
        or "candidate" not in record
    ):
        raise ValueError("invalid route record")
    candidate = record["candidate"]
    if candidate is not None and (
        not isinstance(candidate, dict)
        or not isinstance(candidate.get("journey"), dict)
    ):
        raise ValueError("invalid candidate")
    journey = candidate["journey"] if candidate is not None else None
    digest = hashlib.sha256(line).digest()
    if journey is None:
        return Answer(digest, None)
    a, b = seconds(journey["departureTime"]), seconds(journey["arrivalTime"])
    if a > b or b - a != journey["durationSeconds"]:
        raise ValueError("inconsistent journey duration")
    if (case.reverse and b > case.at) or (not case.reverse and a < case.at):
        raise ValueError("journey on the wrong side of the query clock")
    legs = journey["legs"]
    shaped = sum(
        len((leg.get("geometry") or {}).get("coordinates", [])) >= 2 for leg in legs
    )
    times = None
    if candidate is not None and "boardings" in journey:
        values = [
            journey.get(field)
            for field in ("boardings", "walkingSeconds", "waitingSeconds")
        ]
        if (
            all(type(x) is int and x >= 0 for x in values)
            and type(candidate.get("estimated")) is bool
        ):
            times = JourneyTimes(
                a, b, values[0], values[1], values[2], candidate["estimated"]
            )
    return Answer(digest, a if case.reverse else b, len(legs), shaped, times)


def compare_walking(before: list[Answer], after: list[Answer]) -> Record:
    """Compare two calls at identical clocks, allowing a different ride."""
    saved: list[int] = []
    waiting: list[int] = []
    estimate_changes = 0
    for i, (x, y) in enumerate(zip(before, after, strict=True), 1):
        if x.endpoint is None and y.endpoint is None:
            continue
        a, b = x.times, y.times
        if a is None or b is None:
            raise ValueError(
                f"coverage changed or journey times missing at request {i}"
            )
        if (a.departure, a.arrival, a.boardings) != (
            b.departure,
            b.arrival,
            b.boardings,
        ):
            raise ValueError(f"clock or boarding count changed at request {i}")
        if b.walking > a.walking:
            raise ValueError(f"walking increased at request {i}")
        estimate_changes += a.estimated != b.estimated
        if a.walking > b.walking:
            saved.append(a.walking - b.walking)
            waiting.append(b.waiting - a.waiting)
    return {
        "less_walking": len(saved),
        "walking_saved_s": sum(saved),
        "with_extra_wait": sum(t > 0 for t in waiting),
        "extra_wait_s": sum(t for t in waiting if t > 0),
        "waiting_saved_s": sum(-t for t in waiting if t < 0),
        "estimate_status_changes": estimate_changes,
    }


def compare(
    cases: list[Case], before: list[Answer], after: list[Answer], exact: bool
) -> Record:
    differences = []
    missing = added = lost = changed = 0
    for i, (case, x, y) in enumerate(zip(cases, before, after, strict=True)):
        if x != y:
            changed += 1
        if exact and x != y:
            raise ValueError(f"Viafold response changed at request {i + 1}")
        if x.endpoint is None and y.endpoint is None:
            missing += 1
        elif x.endpoint is None:
            added += 1
        elif y.endpoint is None:
            lost += 1
        else:
            differences.append((x.endpoint - y.endpoint) * (-1 if case.reverse else 1))
    return {
        "changed_replies": changed,
        "neither": missing,
        "reference_only": lost,
        "viafold_only": added,
        "both": len(differences),
        "same_clock": differences.count(0),
        "earlier_arrival_or_later_departure_viafold": sum(d > 0 for d in differences),
        "earlier_arrival_or_later_departure_reference": sum(d < 0 for d in differences),
        "median_absolute_gap_s": statistics.median(map(abs, differences))
        if differences
        else None,
        "gap_above_300_s": sum(abs(d) > 300 for d in differences),
    }


@dataclass(frozen=True)
class Engine:
    binary: Path
    graph: Path
    prefer_less_walking: bool = False

    def run(self, cases: list[Case], passes: int) -> tuple[list[Answer], Record]:
        cmd: list[str | Path] = [self.binary.resolve(), "stream"]
        cmd.append(self.graph.resolve())
        payloads = [
            c.encode(prefer_less_walking=self.prefer_less_walking) for c in cases
        ]
        reference: list[Answer] = []
        latencies: list[list[float]] = []
        started = time.perf_counter()
        with subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        ) as proc:
            assert proc.stdin is not None and proc.stdout is not None
            try:
                for n in range(passes):
                    times = []
                    for i, (case, request) in enumerate(
                        zip(cases, payloads, strict=True)
                    ):
                        before = started if n == 0 and i == 0 else time.perf_counter()
                        proc.stdin.write(request)
                        proc.stdin.flush()
                        line = proc.stdout.readline()
                        times.append((time.perf_counter() - before) * 1000)
                        try:
                            result = answer(line, case)
                        except (ValueError, TypeError, AttributeError, KeyError) as exc:
                            raise RuntimeError(
                                f"invalid engine response at request {i + 1}"
                            ) from exc
                        if n == 0:
                            reference.append(result)
                        elif result != reference[i]:
                            raise RuntimeError(
                                f"response changed on replay at request {i + 1}"
                            )
                    latencies.append(times)
                proc.stdin.close()
                if proc.stdout.read(1):
                    raise RuntimeError("unexpected extra response")
                _, status, usage = os.wait4(proc.pid, 0)
                proc.returncode = os.waitstatus_to_exitcode(status)
                if proc.returncode:
                    raise RuntimeError(f"engine exited with status {proc.returncode}")
            finally:
                if proc.returncode is None:
                    proc.kill()
        return reference, {
            "cpu_s": usage.ru_utime + usage.ru_stime,
            "elapsed_s": time.perf_counter() - started,
            "peak_bytes": usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024),
            "startup_and_first_reply_ms": latencies[0][0],
            "first_pass": latencies[0][1:],
            "replays": [x for row in latencies[1:] for x in row],
        }


def report(samples: list[Record], results: list[Answer]) -> Record:
    data: Record = {
        k: statistics.median(s[k] for s in samples)
        for k in ("elapsed_s", "cpu_s", "peak_bytes", "startup_and_first_reply_ms")
    }
    for label in ("first_pass", "replays"):
        values = sorted(x for s in samples for x in s[label])
        data[label] = {
            "responses": len(values),
            "p50_ms": statistics.median(values) if values else None,
            "p95_ms": values[math.ceil(0.95 * len(values)) - 1] if values else None,
        }
    data.update(
        legs=sum(x.legs for x in results),
        legs_with_shapes=sum(x.shapes for x in results),
    )
    return data


def measure(
    cases: list[Case],
    engines: dict[str, Engine],
    repeats: int,
    passes: int,
    exact: bool,
) -> Record:
    results: dict[str, list[Answer]] = {}
    runs: dict[str, list[Record]] = {k: [] for k in engines}
    for i in range(repeats):
        for name in list(engines) if i % 2 == 0 else list(reversed(engines)):
            values, sample = engines[name].run(cases, passes)
            if results.setdefault(name, values) != values:
                raise RuntimeError(
                    f"{name} returned inconsistent results across processes"
                )
            runs[name].append(sample)
    data: Record = {
        "exact": exact,
        "requests_per_pass": len(cases),
        "passes": passes,
        "fresh_processes_per_engine": repeats,
        "coverage": compare(cases, results["reference"], results["viafold"], exact),
        "measurements": {
            name: report(samples, results[name]) for name, samples in runs.items()
        },
    }
    if engines["viafold"].prefer_less_walking:
        data["walking"] = compare_walking(results["reference"], results["viafold"])
    return data


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    control = parser.add_mutually_exclusive_group(required=True)
    control.add_argument(
        "--compare-walking",
        action="store_true",
        help="use one binary and compare the optional walking preference with its default",
    )
    control.add_argument(
        "--baseline",
        type=Path,
        help="another Viafold executable that reads the same graph",
    )
    parser.add_argument(
        "--compare-coverage",
        action="store_true",
        help="report changed journeys instead of requiring identical responses",
    )
    parser.add_argument(
        "--repeats", type=int, default=4, help="fresh pairs of processes"
    )
    parser.add_argument(
        "--passes", type=int, default=5, help="total passes in each process"
    )
    args = parser.parse_args()
    if sys.platform not in {"darwin", "linux"} or min(args.repeats, args.passes) < 1:
        parser.error("use Linux or macOS and positive counts")
    cases = []
    with args.workload.open("rb") as f:
        for i, line in enumerate(f, 1):
            try:
                cases.append(Case.parse(json.loads(line)))
            except (ValueError, TypeError, KeyError):
                parser.error(f"invalid request at line {i}")
    if not cases:
        parser.error("empty workload")
    if args.compare_walking and args.compare_coverage:
        parser.error("--compare-walking requires identical coverage")
    reference = Engine(args.baseline or args.binary, args.graph)
    engines = {
        "reference": reference,
        "viafold": Engine(args.binary, args.graph, args.compare_walking),
    }
    try:
        data = measure(
            cases,
            engines,
            args.repeats,
            args.passes,
            not (args.compare_coverage or args.compare_walking),
        )
    except (ValueError, RuntimeError) as e:
        parser.error(str(e))
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
