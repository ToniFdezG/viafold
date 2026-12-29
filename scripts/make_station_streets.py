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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New .osm.pbf file")
    parser.add_argument("--approach", choices=["surface", "tunnel", "covered"])
    args = parser.parse_args()
    with args.output.open("xb") as target:
        target.write(approach(args.approach) if args.approach else islands())
