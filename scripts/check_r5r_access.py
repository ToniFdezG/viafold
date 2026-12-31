"""Create temporary controls for the street direction test in check_r5r_access.R."""

import csv
from hashlib import sha256
from importlib import import_module
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from typing import Any

# Only the public sample from r5r 2.5.0 is a valid input to this regression.
FILES = {
    "poa_osm.pbf": "d0d692b2b13c3ccabb494856966ea40068fbb3b6d5534b70b9234c74f465787d",
    "poa_trensurb.zip": "1c0162e0b7c76604c79037e9e9879f94325989b3775cec854e93fe9473fd99f1",
    "poa_eptc.zip": "90f9e66980efc998d4bf69f13b760b93bb85bf41f884eb6818629cd261a547ba",
    "poa_hexgrid.csv": "3d13dd1bc8eca8b81facf131899469a00c19fc7bc18dbe1da64c6ec9332a27cf",
}


def topology(obj: Any) -> object:
    if obj.is_node():
        return obj.location.x, obj.location.y
    if obj.is_way():
        return tuple(node.ref for node in obj.nodes)
    return tuple((m.type, m.ref, m.role) for m in obj.members)


def control(source: Path, target: Path, way: int | None, change: str) -> None:
    osm = import_module("osmium")

    def labels(obj: Any) -> dict[str, str]:
        tags = dict(obj.tags)
        if obj.is_way() and obj.id == way:
            if change == "remove":
                del tags["conveying"]
            elif change == "reverse":
                tags["conveying"] = "backward"
            elif change == "explicit":
                tags["oneway:foot"] = "yes"
            else:
                raise ValueError("Invalid map control")
        return tags

    with osm.SimpleWriter(str(target)) as writer:
        for obj in osm.FileProcessor(source):
            if obj.is_way() and obj.id == way:
                writer.add(obj.replace(tags=labels(obj)))
            else:
                writer.add(obj)

    changed = 0
    for a, b in zip(osm.FileProcessor(source), osm.FileProcessor(target), strict=True):
        if (
            a.type_str() != b.type_str()
            or a.id != b.id
            or topology(a) != topology(b)
            or labels(a) != dict(b.tags)
        ):
            raise ValueError("Unexpected change to the map")
        changed += dict(a.tags) != dict(b.tags)
    if changed != int(way is not None):
        raise ValueError("Expected one changed way or an unchanged round trip")


def access(cli: Path, source: Path, streets: Path, bus: bool) -> tuple[int | None, ...]:
    with (source / "poa_hexgrid.csv").open(encoding="utf-8-sig", newline="") as grid:
        point = list(csv.DictReader(grid))[10]
    requests = [
        dict(
            op="stop_access",
            point=[float(point["lon"]), float(point["lat"])],
            direction=direction,
            walk_minutes=minutes,
            walk_kmh=3.6,
            max_results=4096,
        )
        for minutes in (20, 60)
        for direction in ("to_stops", "from_stops")
    ]
    with tempfile.TemporaryDirectory() as work:
        data, graph = Path(work) / "input", Path(work) / "graph.viafold"
        data.mkdir()
        shutil.copyfile(streets, data / "map.osm.pbf")
        shutil.copy(source / "poa_trensurb.zip", data)
        if bus:
            shutil.copy(source / "poa_eptc.zip", data)
        subprocess.run(
            [cli, "build", data, graph], check=True, capture_output=True, timeout=90
        )
        reply = subprocess.run(
            [cli, "stream", graph],
            input="".join(json.dumps(q) + "\n" for q in requests),
            text=True,
            check=True,
            capture_output=True,
            timeout=90,
        )
    times: list[int | None] = []
    for query, line in zip(requests, reply.stdout.splitlines(), strict=True):
        row = json.loads(line)
        if (
            row["type"] != "stop_access"
            or row["direction"] != query["direction"]
            or row["truncated"]
            or row["matched"] != len(row["stops"])
        ):
            raise ValueError("Expected a complete access inventory")
        matches = [s["seconds"] for s in row["stops"] if s["id"] == "MR"]
        if len(matches) > 1:
            raise ValueError("Ambiguous stop")
        times.append(matches[0] if matches else None)
    return tuple(times)


def prepare(cli: Path, source: Path, out: Path) -> None:
    for name, digest in FILES.items():
        if sha256((source / name).read_bytes()).hexdigest() != digest:
            raise ValueError("Check the installed r5r example version")
    out.mkdir()
    original = source / "poa_osm.pbf"
    osm = import_module("osmium")
    ways = sorted(
        obj.id
        for obj in osm.FileProcessor(original)
        if obj.is_way()
        and obj.tags.get("highway") == "steps"
        and obj.tags.get("conveying") == "forward"
    )
    unchanged = (None, 973, None, 973)
    connected = (972, 973, 972, 973)
    reversed_link = (972, None, 972, None)
    copy = out / "roundtrip.osm.pbf"
    control(original, copy, None, "copy")
    for bus in (False, True):
        for streets in (original, copy):
            if access(cli, source, streets, bus) != unchanged:
                raise ValueError("Check source access and map round trip")
    selected = []
    for way in ways:
        relaxed = out / f"{way}.osm.pbf"
        control(original, relaxed, way, "remove")
        result = access(cli, source, relaxed, False)
        if (
            result not in (unchanged, connected)
            or access(cli, source, relaxed, True) != result
        ):
            raise ValueError("Check the two access limits and the feed subsets")
        if result == connected:
            selected.append(way)
    if selected != [368222624]:
        raise ValueError("Check which directed connection explains the difference")
    for label, expected in (("explicit", unchanged), ("reverse", reversed_link)):
        streets = out / f"{label}.osm.pbf"
        control(original, streets, selected[0], label)
        for bus in (False, True):
            if access(cli, source, streets, bus) != expected:
                raise ValueError("Check the direction of the selected connection")
    print(f"Checked {len(ways)} one-way escalators and both walking directions.")


if __name__ == "__main__":
    command, folder, output = map(Path, sys.argv[1:])
    try:
        prepare(command, folder, output)
    except (OSError, subprocess.SubprocessError) as error:
        sys.exit(
            f"Check the example inputs, CLI and temporary storage ({type(error).__name__})"
        )
