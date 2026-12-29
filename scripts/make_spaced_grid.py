"""Make a street grid with no shared coordinate prefixes between shape points.

The default graph is small. Increase --side for a local memory benchmark.
All coordinates and requests are synthetic. Store generated files outside Git.
"""

import argparse
from collections.abc import Iterator
import json
from pathlib import Path

from make_grid import block, field, signed, varint

# The PBF uses the default 10^-7 degree unit. Every step changes one
# coordinate's high word. Intersections use the same node in both ways.
STEP = 1 << 16
GAP = 11
STRINGS = field(1, b"".join(field(1, x) for x in (b"", b"highway", b"residential")))


def axis(side: int, index: int) -> int:
    return (index - (side - 1) * GAP // 2) * STEP


def grid_blocks(side: int) -> Iterator[bytes]:
    """Write all nodes before any ways and bound the size of each blob."""
    yield block(b"OSMHeader", field(4, b"OsmSchema-V0.6"))
    length = (side - 1) * GAP + 1
    for ways in [False, True]:
        new_id = side**2
        way_id = 0
        for vertical in [False, True]:
            for line in range(side):
                nodes = bytearray()
                ids = []
                for pos in range(length):
                    x, y = (line * GAP, pos) if vertical else (pos, line * GAP)
                    if pos % GAP == 0:
                        node_id = 1 + (y // GAP) * side + x // GAP
                        if vertical and not ways:
                            continue
                    else:
                        new_id += 1
                        node_id = new_id
                    if ways:
                        ids.append(node_id)
                    else:
                        node = (
                            field(1, signed(node_id))
                            + field(8, signed(axis(side, y)))
                            + field(9, signed(axis(side, x)))
                        )
                        nodes.extend(field(1, node))
                if ways:
                    # Split at crossings to keep the longest way under 2,000 nodes.
                    for start in range(0, length - 1, 100 * GAP):
                        row = ids[start : start + 100 * GAP + 1]
                        refs = b"".join(
                            varint(signed(v - u))
                            for u, v in zip([0] + row[:-1], row, strict=True)
                        )
                        way_id += 1
                        tags = field(2, varint(1)) + field(3, varint(2))
                        nodes.extend(field(3, field(1, way_id) + tags + field(8, refs)))
                yield block(b"OSMData", STRINGS + field(2, bytes(nodes)))


def requests(side: int, mixed: bool) -> Iterator[bytes]:
    """Short walks in both directions. Each crosses an intersection."""
    for i in range(24):
        x = GAP * (1 + (7 * i) % (side - 2))
        y = GAP * (1 + (13 * i) % (side - 2))
        a, b = axis(side, x) / 1e7, axis(side, y) / 1e7
        speed = (3.6, 4.5, 5.4)[i % 3] if mixed else 4.5
        row = dict(
            op="route",
            mode="walk",
            origin=[axis(side, x - 2) / 1e7, b],
            destination=[a, axis(side, y + 2) / 1e7],
            date=20260715,
            arrive_by=bool(i % 2),
            at_s=28800 + 60 * i,
            limits=dict(walk_kmh=speed, walk_minutes=60, trip_minutes=120),
        )
        yield json.dumps(row, separators=(",", ":")).encode() + b"\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "directory", type=Path, help="A new directory under a trusted parent"
    )
    parser.add_argument(
        "--side", default=32, type=int, help="Intersections per side from 8 to 512"
    )
    args = parser.parse_args()
    if not 8 <= args.side <= 512:
        parser.error("Choose a side length between 8 and 512")
    args.directory.mkdir()
    with (args.directory / "spaced.osm.pbf").open("xb") as file:
        file.writelines(grid_blocks(args.side))
    for label, mixed in [("fixed", False), ("mixed", True)]:
        with (args.directory / f"{label}.ndjson").open("xb") as file:
            file.writelines(requests(args.side, mixed))


if __name__ == "__main__":
    main()
