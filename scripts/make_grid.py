"""Generate a small OSM PBF around the synthetic VIGO 0.5.0 transfer stops.

The 11 by 11 crossings clear Peabiru's 40-vertex street island threshold.
An uncompressed OSM PBF with ordinary nodes keeps the fixture deterministic.
No real street or passenger data is included.
"""

import argparse
from itertools import chain
from pathlib import Path


def varint(number: int) -> bytes:
    """Encode an unsigned protobuf integer."""
    if number < 0:
        raise ValueError("Negative integer in an unsigned field")
    result = bytearray()
    while number >= 128:
        result.append((number & 127) | 128)
        number >>= 7
    result.append(number)
    return bytes(result)


def signed(number: int) -> int:
    """Map a signed protobuf integer to its zigzag representation."""
    return 2 * number if number >= 0 else -2 * number - 1


def field(tag: int, value: bytes | int) -> bytes:
    """Encode the two wire types used by this fixture."""
    if isinstance(value, int):
        return varint(tag << 3) + varint(value)
    return varint((tag << 3) | 2) + varint(len(value)) + value


def block(name: bytes, content: bytes) -> bytes:
    """Prefix a raw PBF blob with its length-delimited blob header."""
    blob = field(1, content)
    header = field(1, name) + field(3, len(blob))
    return len(header).to_bytes(4, "big") + header + blob


def grid(signal: bool = False, barriers: bool = False) -> bytes:
    """Create connected residential streets with A, X and B on the diagonal."""
    rows: list[list[int]] = []
    nodes = bytearray()
    ways = bytearray()
    for y in range(11):
        row = []
        for x in range(11):
            idx = 11 * y + x + 1
            row.append(idx)
            # PBF default granularity is one ten-millionth of a degree.
            lat = 389_000_000 + y * 10_000
            lon = -770_500_000 + x * 20_000
            node = field(1, signed(idx)) + field(8, signed(lat)) + field(9, signed(lon))
            if signal and (x, y) in ((0, 1), (1, 1)):
                # One pedestrian crossing and one vehicle signal.
                node += field(2, varint(4 if x == 0 else 1)) + field(3, varint(3))
            if barriers and (x, y) in ((5, 5), (5, 7)):
                # One physical barrier, one explicit denial at a single node.
                key, value = (6, 7) if y == 5 else (4, 5)
                node += field(2, varint(key)) + field(3, varint(value))
            nodes.extend(field(1, node))
        rows.append(row)

    if signal:
        # A standalone metro marker, never a parking node or street.
        marker = field(1, signed(201)) + field(2, bytes([5, 7, 9])) + field(3, bytes([6, 8, 10]))
        marker += field(8, signed(389_010_000)) + field(9, signed(-770_500_000))
        nodes.extend(field(1, marker))
    for idx, street in enumerate(chain(rows, zip(*rows, strict=True)), 1):
        previous = 0
        refs = bytearray()
        for current in street:
            refs.extend(varint(signed(current - previous)))
            previous = current
        tags = field(2, varint(1)) + field(3, varint(2))
        if barriers and idx == 2:
            tags = field(2, varint(1)) + field(3, varint(3))
        if barriers and idx == 10:
            tags = field(2, bytes([1, 4])) + field(3, bytes([2, 5]))
        ways.extend(field(3, field(1, idx) + tags + field(8, bytes(refs))))

    strings = b"".join(field(1, item) for item in (b"", b"highway", b"residential"))
    if signal:
        strings += field(1, b"traffic_signals") + field(1, b"crossing")
        for value in (b"railway", b"station", b"subway", b"yes", b"ref", b"M"):
            strings += field(1, value)
    if barriers:
        for value in (b"steps", b"wheelchair", b"no", b"barrier", b"turnstile"):
            strings += field(1, value)
    data = field(1, strings) + field(2, bytes(nodes)) + field(2, bytes(ways))
    return block(b"OSMHeader", field(4, b"OsmSchema-V0.6")) + block(b"OSMData", data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New .osm.pbf file")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--barriers", action="store_true", help="Add inaccessible nodes and streets")
    mode.add_argument("--signal", action="store_true", help="Add one signal at Market")
    args = parser.parse_args()
    with args.output.open("xb") as target:
        target.write(grid(args.signal, args.barriers))
