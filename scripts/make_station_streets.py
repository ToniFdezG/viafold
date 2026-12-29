"""Build street approaches and small components beside synthetic stations."""

import argparse
from pathlib import Path

from make_grid import block, field, grid, signed, varint


def islands() -> bytes:
    """The north island has 40 vertices with steps and 39 without them."""
    strings = b"".join(
        field(1, item) for item in (b"", b"highway", b"footway", b"steps")
    )
    nodes, ways = bytearray(), bytearray()
    # North and exit coordinates from station_entrances, in OSM units.
    # No vertex belongs to the underlying grid. Keep each segment on
    # a separate way so no interior node disappears into a long edge.
    for start, lon, lat, count, step in [
        (201, -770_496_003, 389_001_207, 40, 110),
        (301, -770_305_003, 389_098_713, 39, -110),
    ]:
        for i in range(count):
            idx = start + i
            node = (
                field(1, signed(idx))
                + field(8, signed(lat))
                + field(9, signed(lon + step * i))
            )
            nodes.extend(field(1, node))
            if i:
                tags = field(2, varint(1)) + field(3, varint(3 if i == 39 else 2))
                refs = varint(signed(idx - 1)) + varint(signed(1))
                ways.extend(field(3, field(1, idx) + tags + field(8, refs)))
    data = field(1, strings) + field(2, bytes(nodes)) + field(2, bytes(ways))
    return grid() + block(b"OSMData", data)


def approach(kind: str) -> bytes:
    """Connect the same two grid nodes with an underground or surface path."""
    strings = b"".join(
        field(1, item)
        for item in (b"", b"highway", b"footway", b"tunnel", b"yes", b"covered")
    )
    nodes, ways = bytearray(), bytearray()
    # The west exit lies on the bend, 4.45 m north of the grid.
    for idx, lon, lat in [
        (201, -770_396_000, 389_050_400),
        (202, -770_393_000, 389_056_000),
    ]:
        node = field(1, signed(idx)) + field(8, signed(lat)) + field(9, signed(lon))
        nodes.extend(field(1, node))
    for way, start, end in [(301, 61, 201), (302, 201, 202), (303, 202, 72)]:
        keys, values = varint(1), varint(2)
        if way != 303 and kind != "surface":
            keys += varint(3 if kind == "tunnel" else 5)
            values += varint(4)
        refs = varint(signed(start)) + varint(signed(end - start))
        tags = field(2, keys) + field(3, values)
        ways.extend(field(3, field(1, way) + tags + field(8, refs)))
    data = field(1, strings) + field(2, bytes(nodes)) + field(2, bytes(ways))
    return grid() + block(b"OSMData", data)


def directions() -> bytes:
    """Diagonal shortcuts drawn southwest to northeast on the grid."""
    table = {"": 0}
    ways = bytearray()

    def string(value: str) -> bytes:
        return varint(table.setdefault(value, len(table)))

    def diagonal(idx: int, start: int, highway: str, **rules: str) -> None:
        tags = {"highway": highway, **rules}
        keys = b"".join(map(string, tags))
        values = b"".join(map(string, tags.values()))
        refs = varint(signed(start)) + varint(signed(12))
        way = field(1, idx) + field(2, keys) + field(3, values) + field(8, refs)
        ways.extend(field(3, way))

    # The first diagonal is the transfer in walking_transfer.zip.
    diagonal(401, 61, "steps", conveying="forward", incline="down")
    diagonal(402, 25, "steps", conveying="backward", incline="up")
    diagonal(403, 89, "footway", conveying="forward")
    diagonal(404, 8, "footway", conveying="backward")
    diagonal(405, 92, "residential", **{"foot:forward": "no"})
    diagonal(406, 96, "residential", **{"foot:backward": "no"})
    diagonal(407, 39, "steps", conveying="backward", **{"oneway:foot": "yes"})
    diagonal(408, 34, "footway", conveying="forward", **{"foot:forward": "no"})
    diagonal(409, 51, "residential", **{"foot:forward": "no", "foot:backward": "no"})
    diagonal(410, 78, "footway", conveying="backward", foot="no")
    diagonal(411, 103, "steps", conveying="reversible", **{"oneway:foot": "-1"})
    diagonal(412, 107, "footway", conveying="yes", **{"foot:backward": "no"})
    strings = b"".join(field(1, value.encode("ascii")) for value in table)
    return grid() + block(b"OSMData", field(1, strings) + field(2, bytes(ways)))


def endpoints(direction: str) -> bytes:
    """Two upper landings on a one-way detour over the top of the grid."""
    strings = b"".join(
        field(1, item)
        for item in (
            b"",
            b"highway",
            b"footway",
            b"conveying",
            direction.encode("ascii"),
        )
    )
    nodes, ways = bytearray(), bytearray()
    for idx, lon in [(201, -770_480_000), (202, -770_460_000), (203, -770_500_000)]:
        node = (
            field(1, signed(idx))
            + field(8, signed(389_110_000))
            + field(9, signed(lon))
        )
        nodes.extend(field(1, node))
    # Draw the top edge first. Both landings select it on a tie, so
    # sharing a projected edge cannot imply a walk in both directions.
    # The branch to 203 has no other connection to the grid.
    for way, start, end in [
        (401, 201, 202),
        (402, 112, 201),
        (403, 202, 113),
        (404, 201, 203),
    ]:
        refs = varint(signed(start)) + varint(signed(end - start))
        tags = field(2, bytes([1, 3])) + field(3, bytes([2, 4]))
        ways.extend(field(3, field(1, way) + tags + field(8, refs)))
    data = field(1, strings) + field(2, bytes(nodes)) + field(2, bytes(ways))
    return grid() + block(b"OSMData", data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New .osm.pbf file")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--directions", action="store_true")
    mode.add_argument("--endpoints", choices=["forward", "backward"])
    mode.add_argument("--approach", choices=["surface", "tunnel", "covered"])
    args = parser.parse_args()
    with args.output.open("xb") as target:
        if args.directions:
            target.write(directions())
        elif args.endpoints:
            target.write(endpoints(args.endpoints))
        else:
            target.write(approach(args.approach) if args.approach else islands())
