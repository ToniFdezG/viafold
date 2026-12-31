"""Fixed synthetic workloads and a separate CLI oracle for every HTTP response."""

from dataclasses import dataclass
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
from typing import Any

import make_schedules

FIXTURES = Path(__file__).resolve().parents[2] / "tests" / "fixtures"
SERVICES = ("scheduled", "frequency")
OPERATIONS = ("matrix", "depart", "arrive")
SEED = 1729
COUNT = 24


def network(folder: Path, service: str) -> dict[str, str]:
    """Generate only the public suite. There is deliberately no input path option."""
    if service == "scheduled":
        make_schedules.generate(folder, trips=480, overtake=False)
    elif service == "frequency":
        folder.mkdir()
        for name in ("grid.osm.pbf", "loop_frequencies.zip"):
            shutil.copyfile(FIXTURES / name, folder / name)
    else:
        raise ValueError("unknown service")
    return {
        f.name: sha256(f.read_bytes()).hexdigest() for f in sorted(folder.iterdir())
    }


def requests(operation: str) -> list[bytes]:
    """Use the same clocks and points for both services, including reverse trips."""
    if operation not in OPERATIONS:
        raise ValueError("unknown operation")
    points = [[(-77050 + i) / 1000, (77800 + i) / 2000] for i in range(21)]
    result = []
    for i in range(COUNT):
        start = 7 * 3600 + 30 * 60 + 109 * i
        query: dict[str, Any] = dict(
            date=20260715,
            limits=dict(walk_minutes=5, trip_minutes=60, rides=2, seed=SEED),
        )
        if operation == "matrix":
            query.update(
                op="matrix",
                origins=[points[(i + 3 * j) % 21] for j in range(8)],
                destinations=points[::2],
                departures_s=[start],
                sampling=dict(window_minutes=5, draws_per_minute=3, percentiles=[50]),
            )
        else:
            origin, destination = points[i % 7], points[-1 - (i * 3) % 7]
            if i % 6 == 5:
                origin, destination = destination, origin
            arrive = operation == "arrive"
            query.update(
                op="route",
                origin=origin,
                destination=destination,
                at_s=start + (2100 if arrive else 0),
                arrive_by=arrive,
                allow_estimates=True,
            )
        result.append(json.dumps(query, sort_keys=True, separators=(",", ":")).encode())
    return result


@dataclass(frozen=True)
class Answers:
    digests: tuple[bytes, ...]
    cells: tuple[int | bytes | None, ...]
    estimated: int

    @property
    def reference(self) -> str:
        # measure_http hashes the concatenated per-request SHA-256 digests.
        return sha256(b"".join(self.digests)).hexdigest()

    @property
    def found(self) -> int:
        return sum(v is not None for v in self.cells)

    def difference(self, other: "Answers") -> dict[str, int]:
        lost = gained = changed = 0
        for a, b in zip(self.cells, other.cells, strict=True):
            if a != b:
                if a is None:
                    gained += 1
                elif b is None:
                    lost += 1
                else:
                    changed += 1
        responses = sum(
            a != b for a, b in zip(self.digests, other.digests, strict=True)
        )
        return dict(lost=lost, gained=gained, changed=changed, responses=responses)


def decode(inputs: list[bytes], data: bytes) -> Answers:
    """Check full framing and preserve the position of every cell, including nulls."""
    lines = iter(data.splitlines(keepends=True))
    digests = []
    cells: list[int | bytes | None] = []
    estimated = 0

    def frame() -> dict[str, Any]:
        line = next(lines, b"")
        if not line.endswith(b"\n"):
            raise ValueError("truncated response")
        digest.update(line)
        obj = json.loads(line)
        if not isinstance(obj, dict):
            raise ValueError("invalid frame")
        return obj

    for raw in inputs:
        query = json.loads(raw)
        digest = sha256()
        if query["op"] == "route":
            row = frame()
            if row.get("type") != "route" or "candidate" not in row:
                raise ValueError("missing journey response")
            trip = row["candidate"]
            if trip is not None:
                if (
                    not isinstance(trip, dict)
                    or type(trip.get("estimated")) is not bool
                ):
                    raise ValueError("invalid journey")
                estimated += int(trip["estimated"])
            cells.append(None if trip is None else digest.digest())
        else:
            for index in range(len(query["origins"])):
                row = frame()
                minutes = row.get("minutes")
                if (
                    row.get("type") != "row"
                    or any(
                        type(row.get(field)) is not int
                        for field in ("origin", "sample", "percentile", "departure_s")
                    )
                    or type(row.get("network_has_frequencies")) is not bool
                    or row.get("origin") != index
                    or row.get("sample") != 0
                    or row.get("percentile") != 50
                    or row.get("departure_s") != query["departures_s"][0]
                    or not isinstance(minutes, list)
                    or len(minutes) != len(query["destinations"])
                    or any(
                        v is not None and (type(v) is not int or v < 0) for v in minutes
                    )
                ):
                    raise ValueError("invalid matrix row")
                cells.extend(minutes)
            end = frame()
            if type(end.get("rows")) is not int or end != dict(
                type="end", rows=len(query["origins"])
            ):
                raise ValueError("incomplete matrix")
        digests.append(digest.digest())
    if not inputs or next(lines, None) is not None:
        raise ValueError("unexpected stream length")
    return Answers(tuple(digests), tuple(cells), estimated)


def reference(binary: Path, graph: Path, queries: list[bytes]) -> Answers:
    output = subprocess.run(
        [binary, "stream", graph],
        input=b"\n".join(queries) + b"\n",
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        check=True,
        timeout=60,
    )
    return decode(queries, output.stdout)
