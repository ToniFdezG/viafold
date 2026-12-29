"""Generate pedestrian boundaries on a synthetic, connected street grid."""

import argparse
from pathlib import Path

from make_grid import block, field, grid, signed, varint


def deltas(ids: list[int]) -> bytes:
    """Encode references in OSM order, including negative differences."""
    return b"".join(
        varint(signed(current - previous))
        for previous, current in zip([0, *ids], ids, strict=False)
    )


def areas() -> bytes:
    """Return a PBF with relations after their members and late replacements."""
    strings = {"": 0}
    nodes, ways, relations, changes = (bytearray() for _ in range(4))

    def string(value: str) -> bytes:
        return varint(strings.setdefault(value, len(strings)))

    def attributes(tags: dict[str, str]) -> bytes:
        if not tags:
            return b""
        keys = b"".join(map(string, tags))
        values = b"".join(map(string, tags.values()))
        return field(2, keys) + field(3, values)

    def node(idx: int, x: int, y: int, **tags: str) -> int:
        lat = 389_000_000 + y * 10_000
        lon = -770_500_000 + x * 20_000
        value = field(1, signed(idx)) + attributes(tags)
        nodes.extend(field(1, value + field(8, signed(lat)) + field(9, signed(lon))))
        return idx

    def way(
        idx: int,
        refs: list[int],
        tags: dict[str, str] | None = None,
        *,
        late: bool = False,
    ) -> None:
        value = field(1, idx) + attributes(tags or {}) + field(8, deltas(refs))
        (changes if late else ways).extend(field(3, value))

    def area(
        idx: int,
        members: list[tuple[int, str]],
        tags: dict[str, str] | None = None,
        *,
        late: bool = False,
    ) -> None:
        tags = {"type": "multipolygon", "highway": "pedestrian", **(tags or {})}
        value = field(1, idx) + attributes(tags)
        value += field(8, b"".join(string(role) for _, role in members))
        value += field(9, deltas([member for member, _ in members]))
        value += field(10, bytes([1] * len(members)))
        (changes if late else relations).extend(field(4, value))

    # A diamond touching the east side of the grid at node 44. Two
    # oppositely drawn outer ways connect a small footway to the grid.
    node(1001, 13, 1)
    node(1002, 16, 3)
    node(1003, 13, 5)
    way(101, [44, 1001, 1002], {"leisure": "track"})
    way(102, [44, 1003, 1002])
    hole = [
        node(1004, 12, 3),
        node(1005, 13, 2),
        node(1006, 14, 3),
        node(1007, 13, 4),
    ]
    way(103, [*hole, 1004], {"building": "yes"})
    way(104, [1002, node(1008, 17, 3)], {"highway": "footway"})
    way(105, [1008, node(1009, 18, 3)], {"highway": "residential"})
    area(501, [(102, "outer"), (103, "inner"), (101, "outer")])

    # The other areas share at most one anchor with the grid. Their
    # outer ways can be tested independently by ID.
    for idx in range(200, 243):
        x = idx % 10
        start = 111 + x
        y = 11 + (idx - 200) // 10 * 3
        base = 2000 + 10 * (idx - 200)
        tag = {
            209: {"barrier": "wall"},
            220: {"foot": "no"},
            230: {"foot:backward": "no"},
            231: {"wheelchair": "limited"},
            232: {"highway": "construction"},
            242: {"access": "private"},
        }.get(idx, {})
        node(base, x - 1, y, **tag)
        node(base + 1, x + 1, y)
        if idx in (210, 236):
            start = node(base + 2, x, y + 1)
        ring = [start, base, base + 1, start]
        member_tags = {
            200: {"leisure": "track"},
            201: {"foot": "no"},
            203: {"access": "private"},
            208: {"barrier": "wall"},
            211: {"foot:conditional": "no @ (Mo)"},
            214: {"highway": "residential", "foot": "no"},
            215: {"wheelchair": "no"},
            217: {"tunnel": "yes"},
            218: {"highway": "construction"},
            227: {"oneway:foot": "yes"},
            228: {"disused": "yes"},
            229: {"railway": "abandoned"},
            243: {"highway": "steps"},
        }.get(idx, {})
        relation_tags = {
            202: {"access": "private"},
            207: {"foot": "no"},
            216: {"wheelchair": "no"},
            219: {"area": "no"},
            224: {"abandoned": "yes"},
            225: {"abandoned": "no", "foot": "designated"},
            226: {"access:conditional": "no @ (Mo)"},
            233: {"highway": "abandoned"},
            234: {"type": "boundary"},
            240: {"layer": "1"},
        }.get(idx, {})
        if idx == 205:
            ring.pop()
        if idx == 206:
            ring[2] = 999_999
        if idx == 221:
            ring = [start, base, start]
        if idx == 222:
            ring = [start, base, base + 1, base, start]
        if idx == 237:
            ring[2] = node(base + 3, x - 1, y)
        if idx == 239:
            ring[0] = ring[-1] = 119
        way(idx, ring, member_tags)
        if idx in (236, 239, 242):
            continue
        role = {204: "inner", 223: ""}.get(idx, "outer")
        more = {
            235: [(236, "outer")],  # a disjoint island stays separate
            238: [(239, "inner")],  # rings touching at the grid anchor
            241: [(242, "outer")],  # a forbidden second ring
        }.get(idx, [])
        area(idx + 400, [(idx, role), *more], relation_tags)
        if idx == 212:
            way(idx, ring, {"access": "no"}, late=True)
        if idx == 213:
            area(idx + 400, [(idx, role)], {"type": "route"}, late=True)

    def data(group: bytearray) -> bytes:
        table = b"".join(field(1, value.encode()) for value in strings)
        return block(b"OSMData", field(1, table) + field(2, bytes(group)))

    return grid() + b"".join(data(group) for group in (nodes, ways, relations, changes))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    with parser.parse_args().output.open("xb") as file:
        file.write(areas())
