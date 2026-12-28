"""Replay synthetic transit requests against two native engines on macOS or Linux.

The same-graph mode requires identical Viafold output bytes. With VIGO, compare
coverage and the requested end of each journey instead. Omit real locations,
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

    @classmethod
    def parse(cls, row: Record) -> "Case":
        if set(row) != {"date", "at_s", "arrive_by", "origin", "destination"}:
            raise ValueError("expected date, at_s, arrive_by, origin and destination")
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
        )

    def encode(self, i: int, vigo: bool, bypass: bool) -> bytes:
        q: Record
        if vigo:
            q = {
                "id": str(i),
                "kind": "route",
                "mode": "transit",
                "origin": {"coordinate": self.origin},
                "destination": {"coordinate": self.destination},
                "serviceDate": self.day.isoformat(),
                "time": clock(self.at),
                "timePreference": "arrive_by" if self.reverse else "depart_at",
                "maxTransfers": 2,
                "minimumTransferBufferMinutes": 0,
                "maxWalkKm": 1.2,
                "horizonMinutes": 120,
                "windowMinutes": 0,
                "allowLongWalk": False,
                "includeGeometry": True,
                "includeIntermediateStops": False,
                "disableCache": bypass,
            }
        else:
            q = {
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
        return json.dumps(q, separators=(",", ":")).encode() + b"\n"


@dataclass(frozen=True)
class Answer:
    # VIGO includes execution metadata in its envelope. Only the journey
    # itself is comparable across invocations of that engine.
    fingerprint: bytes
    endpoint: int | None
    legs: int = 0
    shapes: int = 0


def answer(line: bytes, case: Case, i: int, vigo: bool) -> Answer:
    record = json.loads(line)
    if vigo:
        if record.get("schema") != "vigo.route.v1" or record.get("id") != str(i):
            raise ValueError("unexpected VIGO response")
        journey = record.get("journey")
        if record.get("status") != ("ok" if journey else "not_found"):
            raise ValueError("VIGO request failed")
        digest = hashlib.sha256(json.dumps(journey, sort_keys=True).encode()).digest()
    else:
        if record.get("type") != "route":
            raise ValueError("Viafold request failed")
        candidate = record["candidate"]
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
    return Answer(digest, a if case.reverse else b, len(legs), shaped)


def compare(
    cases: list[Case], before: list[Answer], after: list[Answer], exact: bool
) -> Record:
    differences = []
    missing = added = lost = 0
    for i, (case, x, y) in enumerate(zip(cases, before, after, strict=True)):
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
    vigo: bool = False
    bypass: bool = False

    def run(self, cases: list[Case], passes: int) -> tuple[list[Answer], Record]:
        cmd: list[str | Path] = [self.binary.resolve(), "stream"]
        if self.vigo:
            cmd.append("--city")
        cmd.append(self.graph.resolve())
        # Unrelated VIGO tuning from a shell must not change the workload.
        env = {k: v for k, v in os.environ.items() if not k.startswith("VIGO_")}
        env.update(
            RAYON_NUM_THREADS="2",
            VIGO_ROUTING_WALK_SPEED_KPH="3.6",
            VIGO_ROUTING_TRANSFER_RADIUS_M="1000",
        )
        payloads = [c.encode(i, self.vigo, self.bypass) for i, c in enumerate(cases)]
        reference: list[Answer] = []
        latencies: list[list[float]] = []
        started = time.perf_counter()
        with subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=env,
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
                            result = answer(line, case, i, self.vigo)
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
    cases: list[Case], engines: dict[str, Engine], repeats: int, passes: int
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
    reference = engines["reference"]
    return {
        "reference": "vigo" if reference.vigo else "viafold",
        "vigo_cache_bypassed": reference.bypass if reference.vigo else None,
        "requests_per_pass": len(cases),
        "passes": passes,
        "fresh_processes_per_engine": repeats,
        "coverage": compare(
            cases, results["reference"], results["viafold"], not reference.vigo
        ),
        "measurements": {
            name: report(samples, results[name]) for name, samples in runs.items()
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("graph", type=Path)
    parser.add_argument("workload", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/viafold"))
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument(
        "--baseline",
        type=Path,
        help="another Viafold executable that reads the same graph",
    )
    source.add_argument("--vigo", type=Path, help="local VIGO executable")
    parser.add_argument(
        "--city", type=Path, help="VIGO City from the same feeds and PBF"
    )
    parser.add_argument("--disable-vigo-cache", action="store_true")
    parser.add_argument(
        "--repeats", type=int, default=4, help="fresh pairs of processes"
    )
    parser.add_argument(
        "--passes", type=int, default=5, help="total passes in each process"
    )
    args = parser.parse_args()
    if sys.platform not in {"darwin", "linux"} or min(args.repeats, args.passes) < 1:
        parser.error("use Linux or macOS and positive counts")
    if bool(args.vigo) != bool(args.city) or (
        args.disable_vigo_cache and not args.vigo
    ):
        parser.error(
            "use --vigo and --city together, optionally with --disable-vigo-cache"
        )
    cases = []
    with args.workload.open("rb") as f:
        for i, line in enumerate(f, 1):
            try:
                cases.append(Case.parse(json.loads(line)))
            except (ValueError, TypeError, KeyError):
                parser.error(f"invalid request at line {i}")
    if not cases:
        parser.error("empty workload")
    reference = (
        Engine(args.vigo, args.city, True, args.disable_vigo_cache)
        if args.vigo
        else Engine(args.baseline, args.graph)
    )
    engines = {"reference": reference, "viafold": Engine(args.binary, args.graph)}
    try:
        data = measure(cases, engines, args.repeats, args.passes)
    except (ValueError, RuntimeError) as e:
        parser.error(str(e))
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
