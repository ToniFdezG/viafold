"""Check routing examples, responses and failures with JSON Schema 2020-12."""

import argparse
from importlib import import_module
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from typing import Any

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_cli

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests/fixtures"
SCHEMA = ROOT / "schemas/routing.schema.json"
ROWS = {
    "matrix": "row",
    "journey_matrix": "journey_row",
    "journey_durations": "duration_row",
}
OPERATIONS = set(ROWS) | {"route", "plan", "journey_window", "via"}
Record = dict[str, Any]


def local_fields(pairs: list[tuple[str, Any]]) -> Record:
    fields = dict(pairs)
    if len(fields) != len(pairs) or not fields.get("$ref", "#/").startswith("#/"):
        raise ValueError("Duplicate key or external reference in routing schema")
    return fields


def check_schema() -> Any:
    """Check that the file stands alone and each entry point rejects bad records."""
    schema = json.loads(SCHEMA.read_bytes(), object_pairs_hook=local_fields)
    validator = import_module("jsonschema").Draft202012Validator
    validator.check_schema(schema)
    contract = validator(schema)
    query = contract.evolve(schema={"$ref": "#/$defs/Request"})
    response = contract.evolve(schema={"$ref": "#/$defs/Response"})
    sample, trip, _ = transfer()
    changes: list[Record] = [
        {"op": "unknown"},
        {"unknown": 1},
        {"limits": {"typo": 1}},
        {"origins": [[181, 0]]},
        {"destinations": [[0, 0, 0]]},
        {"sampling": {"percentiles": [10, 10]}},
        {"departures_s": [True]},
        {"departures_s": []},
        {"departures_s": [86400]},
        {"mode": "walk"},
        {"cell_budget": 0},
    ]
    for change in changes:
        if contract.is_valid(sample | change):
            raise ValueError("Schema accepted malformed matrix input")
    for invalid in (
        trip | {"arrival_s": 1},
        trip | {"at_s": 86400},
        {
            "type": "journey_row",
            "sample": 0,
            "origin": 0,
            "at_s": 3600,
            "arrive_by": False,
            "cells": [{"status": "unreachable", "duration_s": 0}],
        },
        {"op": "plan", "query": trip, "max_options": 1},
        {"type": "end", "rows": False},
        {"type": "route", "candidate": {}},
        {"type": "error", "message": "bad request", "code": "invalid_query"},
        {
            "type": "error",
            "message": "bad request",
            "code": "unknown",
            "recovery": "retry",
        },
    ):
        if contract.is_valid(invalid):
            raise ValueError("Schema accepted an invalid record")
    end = {"type": "end", "rows": 2}
    if query.is_valid(end) or response.is_valid(sample):
        raise ValueError("Schema confuses request and response")
    query.validate(trip)
    for option in ("adjacent_days", "extended_hours"):
        query.validate(trip | {"at_s": 86400, "limits": {option: True}})
    response.validate(end)
    return contract


def transfer() -> list[Record]:
    return [
        json.loads(line)
        for line in (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()
    ]


def examples() -> list[Record]:
    requests = transfer()
    manual = (ROOT / "docs/protocol.md").read_text(encoding="utf-8")
    for block in manual.split("```json\n")[1:]:
        for line in block.split("\n```", 1)[0].splitlines():
            item = json.loads(line)
            if item.get("op") in OPERATIONS and item not in requests:
                requests.append(item)
    if {r["op"] for r in requests} != OPERATIONS:
        raise ValueError("Add a protocol example for each routing operation")
    return requests


def replay(
    command: Path,
    graph: Path,
    schema: Any,
    requests: list[Record],
    *,
    rollback: bool,
    updates: bool = False,
) -> list[list[Record]]:
    """One local stream on the small fixtures. Compare every frame including the end."""
    args = [str(command), "stream", str(graph)]
    if updates:
        args.extend(["--updates", "fixture", "20260715", str(FIXTURES / "delayed.pb")])
    for q in requests:
        schema.validate(q)
    lines = [*requests, requests[0] | {"synthetic_rejected_field": True}, requests[0]]
    workload = b"".join(json.dumps(q).encode() + b"\n" for q in lines)
    data = subprocess.run(
        args, input=workload, capture_output=True, check=True, timeout=30
    ).stdout
    if not data.endswith(b"\n"):
        raise ValueError("Missing complete output")
    records = iter(json.loads(line) for line in data.splitlines())
    responses: list[list[Record]] = []
    for index, q in enumerate(lines):
        op = q["op"]
        if index == len(requests):
            error = next(records)
            schema.validate(error)
            if (
                error["type"] != "error"
                or "synthetic_rejected_field" in error["message"]
                or (not rollback and error.get("code") != "invalid_query")
            ):
                raise ValueError("Bad query did not fail cleanly")
            continue
        if op not in ROWS:
            rows = [next(records)]
            schema.validate(rows[0])
            if rows[0]["type"] != op:
                raise ValueError("Unexpected single result")
        else:
            samples = len(q["departures_s" if op == "matrix" else "at_s"])
            ranks = len(q.get("sampling", {}).get("percentiles", [50]))
            count = samples * ranks * len(q["origins"])
            rows = []
            for _ in range(count):
                row = next(records)
                schema.validate(row)
                if row["type"] != ROWS[op]:
                    raise ValueError("Unexpected or missing matrix row")
                rows.append(row)
            end = next(records)
            schema.validate(end)
            if end != {"type": "end", "rows": count}:
                raise ValueError("Incorrect terminal count")
        responses.append(rows)
    if next(records, None) is not None or responses.pop() != responses[0]:
        raise ValueError("Inconsistent recovery after an invalid query")
    return responses


def verify(
    source: Path, folder: Path, schema: Any, *, rollback: bool
) -> list[list[Record]]:
    folder.mkdir()
    command = (
        check_cli.install(source, folder / "command", rollback=rollback)
        if source.suffix == ".zip"
        else source.resolve(strict=True)
    )
    inputs = folder / "input"
    inputs.mkdir()
    for name in ("fixture.zip", "grid.osm.pbf"):
        shutil.copyfile(FIXTURES / name, inputs / name)
    graph = folder / "fixture.viafold"
    subprocess.run(
        [command, "build", inputs, graph], check=True, capture_output=True, timeout=30
    )
    requests = examples()
    data = replay(command, graph, schema, requests, rollback=rollback)
    matrix, route, deadline = data[:3]
    if [r["minutes"] for r in matrix] != [[15, 35], [None, None]]:
        raise ValueError("Check whole minutes and null destinations")
    if (
        route[0]["candidate"]["arrival_s"] != 30601
        or deadline[0]["candidate"]["departure_s"] != 28738
    ):
        raise ValueError("Check the journey clocks")
    modes = {"walk": "WALK", "bike": "BICYCLE", "drive": "CAR"}
    streets = [
        q | {"mode": mode, "limits": {"walk_minutes": 60, "trip_minutes": 120}}
        for mode in modes
        for q in requests[1:3]
    ]
    direct = replay(command, graph, schema, streets, rollback=rollback)
    for request, records in zip(streets, direct, strict=True):
        candidate = records[0]["candidate"]
        clock = "arrival_s" if request.get("arrive_by") else "departure_s"
        if (
            candidate is None
            or candidate["modes"] != [modes[request["mode"]]]
            or candidate[clock] != request["at_s"]
            or candidate["arrival_s"] - candidate["departure_s"]
            != candidate["journey"]["durationSeconds"]
        ):
            raise ValueError("Check direct journey modes and elapsed seconds")
    axis = {k: v for k, v in requests[0].items() if k not in ("op", "departures_s")}
    detailed = {
        "op": "journey_matrix",
        **axis,
        "at_s": [30600, 30601],
        "arrive_by": True,
    }
    compact = detailed | {"op": "journey_durations"}
    full, short = replay(command, graph, schema, [detailed, compact], rollback=rollback)
    if (
        full[0]["cells"][1] != {"status": "unreachable"}
        or short[0]["duration_s"][1] is not None
        or full[1]["cells"][1]["duration_s"] != 1863
        or short[1]["duration_s"][1] != 1863
    ):
        raise ValueError("Check the one-second deadline and elapsed seconds")
    live = [
        q | {"at_s": [28500], "arrive_by": False, "allow_estimates": permit}
        for permit in (False, True)
        for q in (detailed, compact)
    ]
    snapshots = replay(command, graph, schema, live, rollback=rollback, updates=True)
    strict, required, allowed, estimated = (group[0] for group in snapshots)
    if (
        strict["cells"][1] != {"status": "estimates_required"}
        or required["duration_s"][1] is not None
        or required["estimates_required"] != [1]
        or required["estimated"]
        or not allowed["cells"][1]["estimated"]
        or estimated["duration_s"][1] != allowed["cells"][1]["duration_s"]
        or estimated["estimated"] != [1]
        or estimated["estimates_required"]
    ):
        raise ValueError("Check strict estimates and compact status lists")
    return [*data, *direct, full, short, *snapshots]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "command", type=Path, help="Trusted Viafold binary or verified CLI archive"
    )
    parser.add_argument(
        "--previous", type=Path, help="Trusted previous command or verified archive"
    )
    args = parser.parse_args()
    schema = check_schema()
    with tempfile.TemporaryDirectory() as work:
        current = verify(args.command, Path(work) / "new", schema, rollback=False)
        if args.previous:
            old = verify(args.previous, Path(work) / "old", schema, rollback=True)
            if old != current:
                raise ValueError(
                    "Published and current responses differ on a shared example"
                )
    print(
        f"Checked {len(OPERATIONS)} routing operations, {len(current)} examples and recovery."
    )


if __name__ == "__main__":
    main()
