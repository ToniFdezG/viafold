"""Reproduce the manual's data diagrams using the local CLI and synthetic feeds."""

import argparse
import json
import math
import re
import shutil
import subprocess
import tempfile
from itertools import groupby
from pathlib import Path
from typing import Any
from xml.etree import ElementTree as ET
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "docs" / "assets"
Record = dict[str, Any]
INK = "#162c40"
TEAL = "#006a72"
RUST = "#a5431f"


# Preserve the original paint attributes for print and viewers without CSS.
# Only the colors used by a diagram need an override in its embedded sheet.
DARK = {
    "white": "#101b27",
    INK: "#e5edf5",
    "#415568": "#bacbdd",
    TEAL: "#52d3c5",
    "#345a7a": "#90bafa",
    RUST: "#ffab7b",
    "#8ed7cd": "#175951",
    "#acdcd7": "#1c5656",
    "#d9efed": "#153942",
    "#dcefed": "#205451",
    "#eff2f5": "#263443",
    "#eff5f7": "#1b2b3c",
    "#718493": "#8fa7be",
    "#738ba0": "#839fb8",
    "#8293a0": "#8198ad",
    "#94a4b3": "#698096",
    "#a8b7c1": "#587187",
    "#adc0ce": "#486177",
    "#b4c1ca": "#546a7f",
    "#c4cdd5": "#536a80",
    "#c5d0d9": "#475d73",
    "#d4dce1": "#42566e",
}


def with_theme(source: str) -> str:
    """Replace only the dark palette. Keep geometry and light colors intact."""
    source = re.sub(r'  <style id="dark">.*?</style>\n', "", source, flags=re.DOTALL)
    selectors: dict[tuple[str, str], list[str]] = {}
    for prop, color in re.findall(r'(fill|stroke)="(white|#[0-9a-f]{6})"', source):
        pair = (prop, color)
        if pair not in selectors:
            selectors[pair] = [f'[{prop}="{color}"]']
    for selector, rules in re.findall(
        r"^\s*([.\w]+)\s*\{([^}]*)\}", source, re.MULTILINE
    ):
        for prop, color in re.findall(r"(fill|stroke): (white|#[0-9a-f]{6})", rules):
            selectors.setdefault((prop, color), []).append(selector)
    lines = ['  <style id="dark">', "    @media (prefers-color-scheme: dark) {"]
    for (prop, color), targets in sorted(selectors.items()):
        lines.append(f"      {', '.join(targets)} {{ {prop}: {DARK[color]} }}")
    lines.extend(["    }", "  </style>", ""])
    return source.replace("  </style>\n", "  </style>\n" + "\n".join(lines), 1)


def verify_asset(
    name: str, narrow: bool, write: bool, drawing: str | None = None
) -> None:
    suffix = "-narrow" if narrow else ""
    target = ASSETS / f"{name}{suffix}.svg"
    if drawing is None:
        drawing = target.read_text(encoding="utf-8")
    expected = with_theme(drawing)
    if write:
        target.write_text(expected, encoding="utf-8")
    elif expected != target.read_text(encoding="utf-8"):
        raise SystemExit(f"Review the data and colors in {target.name}")
    print(f"Verified {target.name}")


def svg(title: str, description: str, width: int, height: int, marks: list[str]) -> str:
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img" aria-labelledby="title description">',
        f'<title id="title">{escape(title)}</title>',
        f'<desc id="description">{escape(description)}</desc>',
        "<style>",
        'text { font: 20px "Helvetica Neue", Arial, sans-serif; font-variant-numeric: tabular-nums; fill: #162c40 }',
        ".head { font-size: 24px; font-weight: 600 }",
        ".key { font-size: 18px; fill: #415568 }",
        ".label { font-weight: 600; paint-order: stroke; stroke: white; stroke-width: 4px; stroke-linejoin: round }",
        "</style>",
        f'<rect width="{width}" height="{height}" fill="white"/>',
        *marks,
    ]
    return "\n  ".join(lines) + "\n</svg>\n"


def text(x: int, y: int, value: str, style: str = "", anchor: str = "middle") -> str:
    kind = f' class="{style}"' if style else ""
    return f'<text x="{x}" y="{y}" text-anchor="{anchor}"{kind}>{escape(value)}</text>'


def path(d: str, stroke: str, width: float = 1, fill: str = "none") -> str:
    return f'<path d="{d}" fill="{fill}" fill-rule="evenodd" fill-opacity="0.8" stroke="{stroke}" stroke-width="{width}" stroke-linejoin="round"/>'


def query(binary: Path, graph: Path, op: str, **params: Any) -> list[Record]:
    data = json.dumps({"op": op, **params}) + "\n"
    raw = subprocess.check_output([binary, "stream", graph], input=data, text=True)
    records = [json.loads(line) for line in raw.splitlines()]
    if op in ("info", "reach", "route", "stop_access"):
        if len(records) != 1 or records[0]["type"] != op:
            raise ValueError(f"{op} did not return one record")
    elif not records or records[-1] != {"type": "end", "rows": len(records) - 1}:
        raise ValueError(f"incomplete {op} result")
    else:
        records.pop()
    return records


Ring = list[list[float]]


def ordered_ring(ring: Ring) -> Ring:
    """Rotate a closed ring for drawing, keeping every vertex and the winding."""
    if len(ring) < 4 or ring[0] != ring[-1]:
        raise ValueError("expected a closed contour")
    points = ring[:-1]
    first = min(points)
    # A contour can visit the same extreme more than once.
    ordered = min(
        points[i:] + points[:i] for i, point in enumerate(points) if point == first
    )
    return [*ordered, first]


def ordered_polygons(polygons: list[list[Ring]]) -> list[list[Ring]]:
    """Remove host-specific traversal order without moving holes between shells."""
    return sorted(
        [ordered_ring(shell), *sorted(map(ordered_ring, holes))]
        for shell, *holes in polygons
    )


def coverage(binary: Path, graph: Path, base: Record, narrow: bool) -> str:
    """Project the actual GeoJSON rings at the same scale on each map."""
    cutoffs = [5, 20, 40]
    (origin,) = base["origins"]
    (start,) = base["departures_s"]
    (reply,) = query(
        binary,
        graph,
        "reach",
        mode="transit",
        origin=origin,
        at_s=start,
        date=base["date"],
        limits=base["limits"],
        cutoffs=cutoffs,
        zoom=12,
    )
    (totals,) = query(
        binary,
        graph,
        "accessibility",
        query=base,
        opportunities=[[3, 5]],
        cutoffs=cutoffs,
    )
    features = sorted(
        reply["collection"]["features"], key=lambda f: f["properties"]["cutoff_minutes"]
    )
    if totals["values"] != [0, 3, 8] or len(features) != len(cutoffs):
        raise ValueError("review the example's job counts or contour set")
    # The fixture has 11 junctions on each axis. Project in Web Mercator
    # to preserve the proportions of the grid used by reach.
    east, north = base["destinations"][-1]
    west, south = origin
    scale = 256 / math.radians(east - west)

    def mercator(lat: float) -> float:
        return math.asinh(math.tan(math.radians(lat)))

    def xy(lon: float, lat: float) -> tuple[float, float]:
        return scale * math.radians(lon - west), scale * (
            mercator(north) - mercator(lat)
        )

    marks = []
    height = xy(west, south)[1]
    grid = "".join(
        f"M{25.6 * i:.1f} 0V{height:.1f}M0 {height * i / 10:.1f}H256" for i in range(11)
    )
    for j, f in enumerate(features):
        if f["properties"]["cutoff_minutes"] != cutoffs[j]:
            raise ValueError("wrong contour order")
        duration = f"{cutoffs[j]} min"
        jobs = f"{totals['values'][j]:.0f} jobs"
        if narrow:
            marks.extend(
                [
                    f'<g transform="translate(24 {22 + j * 205})">',
                    text(285, 74, duration, "head", "start"),
                    text(285, 108, jobs, "", "start"),
                ]
            )
        else:
            marks.extend(
                [
                    f'<g transform="translate({32 + j * 320} 63)">',
                    text(0, -26, duration, "head", "start"),
                    text(256, -27, jobs, "", "end"),
                ]
            )
        polygons = f["geometry"]["coordinates"]
        if len(polygons) != j + 1:
            raise ValueError("review the three connected areas")
        marks.append(path(grid, "#a8b7c1", 0.9))
        for polygon in ordered_polygons(polygons):
            rings = []
            for ring in polygon:
                points = (f"{x:.1f},{y:.1f}" for x, y in (xy(*p) for p in ring))
                rings.append("M" + " ".join(p for p, _ in groupby(points)) + "Z")
            marks.append(path("".join(rings), TEAL, 2, "#8ed7cd"))
        for i, point in enumerate([origin, *base["destinations"]]):
            x, y = xy(*point)
            fill = INK if i == 0 else "white"
            marks.append(
                f'<circle cx="{x:.1f}" cy="{y:.1f}" r="5.5" stroke="{INK}" stroke-width="2.5" fill="{fill}"/>'
            )
            marks.append(
                text(
                    round(x) + [12, 12, -12][i],
                    round(y) + [-10, -10, 24][i],
                    "AXB"[i],
                    "label",
                    "end" if i == 2 else "start",
                )
            )
        marks.append("</g>")
    if narrow:
        marks.extend(
            [
                text(218, 647, "A · Alpha   /   X · Transfer   /   B · Bravo", "key"),
                text(218, 680, "3 jobs at X and 5 jobs at B", "key"),
            ]
        )
    else:
        marks.extend(
            [
                text(32, 276, "A · Alpha", "key", "start"),
                text(352, 276, "X · Transfer · 3 jobs", "key", "start"),
                text(672, 276, "B · Bravo · 5 jobs", "key", "start"),
            ]
        )
    return svg(
        "Transit reach from Alpha at 07:55",
        "Each map uses the same street grid and a five-minute walking limit per leg. At 5 minutes only the origin area is reachable. At 20 minutes Transfer adds 3 jobs. At 40 minutes Bravo adds another 5.",
        436 if narrow else 960,
        706 if narrow else 300,
        marks,
    )


def access(binary: Path, graph: Path, base: Record, narrow: bool) -> str:
    """Check the projected walk and the last usable second at a shifted origin."""
    point = [-77.0492, 38.90025]
    limits = base["limits"]
    params = {"point": point, "walk_minutes": limits["walk_minutes"]}
    (walk,) = query(binary, graph, "stop_access", **params)
    (blocked,) = query(binary, graph, "stop_access", **params, max_snap_m=25)
    (stop,) = walk["stops"]
    seconds = stop["seconds"]
    gap = walk["snap"]["gap_m"]
    connector = walk["snap"]["connector_ms"] // 1000
    q = {
        "date": base["date"],
        "origin": point,
        "destination": base["destinations"][-1],
        "limits": limits,
    }
    (latest,) = query(binary, graph, "route", **q, arrive_by=True, at_s=30601)
    trip = latest["candidate"]
    start = trip["departure_s"]
    (later,) = query(binary, graph, "route", **q, at_s=start + 1)
    if (
        (stop["id"], round(gap, 1), connector, seconds, start)
        != ("A", 27.8, 27, 97, 28642)
        or later["candidate"] is not None
        or blocked["status"] != "beyond_limit"
    ):
        raise ValueError("review the connector, walking time or deadline")
    # The left detail is schematic. The right-hand vertical scale uses
    # one drawing unit per second, including the full boarding margin.
    marks = [
        text(28, 36, "Walk to Alpha", "head", "start"),
        path("M24 296H435" if narrow else "M471 14V278", "#c4cdd5"),
        path("M24 205H435 M64 180V241 M383 180V241", "#94a4b3", 3),
        path("M64 205H260", TEAL, 6),
        path("M171 195l-12 10 12 10", TEAL, 4),
        f'<path d="M260 84V205" fill="none" stroke="{RUST}" stroke-width="4" stroke-dasharray="7 5"/>',
        f'<circle cx="260" cy="84" r="7" fill="{INK}"/>',
        f'<circle cx="260" cy="205" r="6" fill="white" stroke="{TEAL}" stroke-width="3"/>',
        f'<circle cx="64" cy="205" r="8" fill="white" stroke="{INK}" stroke-width="3"/>',
        text(243, 91, "Origin", "", "end"),
        text(277, 138, f"{gap:.1f} m", "", "start"),
        text(277, 162, f"{connector} s", "key", "start"),
        text(145, 183, "Street", "key"),
        text(64, 268, "A", "head"),
        text(260, 268, "Projection", "key"),
        '<g transform="translate(-481 310)">' if narrow else "<g>",
        text(512, 36, "Catch R1 at 08:00", "head", "start"),
        path("M649 84V181", TEAL, 5),
        path("M649 181V242", INK, 5),
        *[
            f'<circle cx="649" cy="{y}" r="6" fill="white" stroke="{INK}" stroke-width="3"/>'
            for y in (84, 181, 242)
        ],
        text(622, 91, trip["journey"]["departureTime"], "", "end"),
        text(622, 188, "07:58:59", "", "end"),
        text(622, 249, "08:00:00", "", "end"),
        text(677, 91, "Leave the origin", "", "start"),
        text(677, 140, f"Walk · {seconds} s", "key", "start"),
        text(677, 188, "Reach Alpha", "", "start"),
        text(677, 219, "Boarding margin · 61 s", "key", "start"),
        text(677, 249, "R1 leaves", "", "start"),
        "</g>",
    ]
    return svg(
        "How a street projection affects a boarding deadline",
        "A 27.8 metre gap contributes 27 seconds to a 97-second walk. The last feasible departure is 07:57:22. Arrive at Alpha at 07:58:59 to allow the 61 seconds required before departure. The street detail is schematic.",
        464 if narrow else 950,
        594 if narrow else 294,
        marks,
    )


def check_execution(binary: Path, graph: Path, base: Record) -> list[Record]:
    """Verify the trace and return its two rides for the stop diagram."""
    start = base["departures_s"][0]
    params = {k: base[k] for k in ("date", "limits")}
    origin, destination = base["origins"][0], base["destinations"][-1]
    (summary,) = query(
        binary,
        graph,
        "matrix",
        **base,
        sampling={"window_minutes": 3, "percentiles": [50]},
    )
    (row,) = query(
        binary,
        graph,
        "journey_matrix",
        **params,
        at_s=[start],
        origins=[origin],
        destinations=[destination],
    )
    (cell,) = row["cells"]
    (result,) = query(
        binary,
        graph,
        "route",
        **params,
        at_s=start,
        origin=origin,
        destination=destination,
    )
    trip = result["candidate"]
    if (
        summary["minutes"] != [14, 34]
        or cell["status"] != "found"
        or cell["boardings"] != 2
        or cell["walking_s"] != 2
        or cell["duration_s"] != 2101
        or trip["arrival_s"] != cell["arrival_s"]
        or trip["departure_s"] != cell["departure_s"]
        or trip["modes"] != ["WALK", "BUS", "BUS", "WALK"]
    ):
        raise ValueError("review the three results in the architecture figure")
    legs = trip["journey"]["legs"]
    if [leg["route"]["id"]["id"] for leg in legs[1:3]] != ["R1", "R2"]:
        raise ValueError("review the predecessor chain in the architecture figure")
    times = []
    for leg in legs[:3]:
        h, m, s = map(int, leg["arrivalTime"].split(":"))
        times.append(3600 * h + 60 * m + s)
    for name in ("network", "network-narrow"):
        svg = ET.parse(ASSETS / f"{name}.svg")

        def table(group: str, order: str) -> list[str | None]:
            marks = svg.findall(f".//*[@id='{group}']/{{*}}text")
            marks.sort(key=lambda t: tuple(float(t.attrib[k]) for k in order))
            return [mark.text for mark in marks]

        # Each line contains its index, stop, service clock, rides and predecessor.
        labels = table("labels", "yx")
        expected = [
            str(field)
            for i, stop in enumerate("AXB")
            for field in [i, stop, times[i], i, i - 1 if i else "—"]
        ]
        if labels != expected:
            raise ValueError(f"{name}: check the selected labels")
        # Columns are in reverse departure order. The worker stores durations
        # through alighting. The access stop has no vehicle arrival.
        samples = table("durations", "xy")
        columns = ["A", "B", "X"]
        for offset in (120, 60, 0):
            dep = start + offset
            clock = f"{dep // 3600:02}:{dep // 60 % 60:02}"
            columns.extend([clock, "—", str(times[2] - dep), str(times[1] - dep)])
        if samples != columns:
            raise ValueError(f"{name}: check the three departure columns")
        text = " ".join(svg.getroot().itertext())
        if not all(mark in text for mark in ("34 min", "2101", "Walk, R1, R2, walk")):
            raise ValueError(f"{name}: missing routing result")
    return [legs[1], legs[2]]


def inputs(info: Record, rides: list[Record], narrow: bool) -> str:
    """Show the two synthetic inputs at the same scale before joining them."""
    if info["stops"] != info["linked_stops"] or info["patterns"] != len(rides):
        raise ValueError("review the example stop links and patterns")
    crossings = info["vertices"] - info["linked_stops"]
    if crossings != 121 or info["directed_edges"] != 440 + 2 * info["linked_stops"]:
        raise ValueError("review the 11 by 11 grid and its bidirectional connectors")
    panels = (
        [(24, 54, 160), (244, 54, 160), (54, 283, 320)]
        if narrow
        else [(26, 76, 242), (364, 76, 242), (692, 76, 242)]
    )
    captions = [
        ("streets", "OSM streets", f"{crossings} crossings"),
        ("trips", "GTFS trips", f"{len(rides)} trips · {info['stops']} stops"),
        ("joined", "One graph", f"{info['directed_edges']} directed edges"),
    ]
    marks = []
    flow = (
        "M104 198V209H324V198 M214 209V224 M207 217L214 224L221 217"
        if narrow
        else "M304 154H328 M316 142V166 M630 154H668 M656 142L668 154L656 166"
    )
    marks.append(path(flow, "#415568", 2.5))
    for (x, y, w), (group, heading, legend) in zip(panels, captions, strict=True):
        # The grid spans .02 degrees east and .01 north, around 38.905 N.
        h = 2 * round(w / (4 * math.cos(math.radians(38.905))))
        marks.append(f'<g id="{group}">')
        marks.append(text(x + w // 2, y - (23 if narrow else 36), heading, "head"))
        marks.append(text(x + w // 2, y + h + (31 if narrow else 46), legend, "key"))
        if group != "trips":
            for step in range(11):
                u, v = x + round(step * w / 10), y + round(step * h / 10)
                marks.extend(
                    [
                        f'<line x1="{u}" x2="{u}" y1="{y}" y2="{y + h}" stroke="#adc0ce" stroke-width="1.5"/>',
                        f'<line x1="{x}" x2="{x + w}" y1="{v}" y2="{v}" stroke="#adc0ce" stroke-width="1.5"/>',
                    ]
                )
        if group != "streets":
            marks.extend(stop_links(rides, x, y, w, h, group == "joined"))
        marks.append("</g>")
    return svg(
        "From OpenStreetMap and GTFS to one graph",
        "Three stops link to street crossings. R1 connects Alpha to Transfer and R2 continues to Bravo. Both the matrix and the route use the same graph.",
        428 if narrow else 960,
        543 if narrow else 304,
        marks,
    )


def stop_links(
    rides: list[Record], x: int, y: int, width: int, height: int, joined: bool
) -> list[str]:
    """Connect stops in timetable order without inferring vehicle shapes."""
    stops = [rides[0]["from"], *(ride["to"] for ride in rides)]
    points = [
        (
            x + round((lon + 77.05) * width / 0.02),
            y + round((38.91 - lat) * height / 0.01),
        )
        for lon, lat in (stop["coordinate"] for stop in stops)
    ]
    marks = []
    for i, color in enumerate([TEAL, "#345a7a"]):
        u, v = points[i]
        end_x, end_y = points[i + 1]
        marks.append(path(f"M{u} {v}L{end_x} {end_y}", color, 6))
        if not joined:
            marks.append(
                text(
                    (u + end_x) // 2 - 12,
                    (v + end_y) // 2 - 14,
                    rides[i]["route"]["shortName"],
                    "label",
                )
            )
    for i, (u, v) in enumerate(points):
        color = [TEAL, INK, "#345a7a"][i]
        marks.append(
            f'<circle cx="{u}" cy="{v}" r="7" stroke="{color}" stroke-width="4" fill="white"/>'
        )
        if joined:
            dx, dy, anchor = [(17, 7, "start"), (-18, 5, "end"), (-17, 7, "end")][i]
            marks.append(text(u + dx, v + dy, stops[i]["name"], "label", anchor))
    return marks


def window(binary: Path, graph: Path, base: Record, narrow: bool) -> str:
    """Compare five separate departure minutes with a single sampled window."""
    (start,) = base["departures_s"]
    departures = [start + i * 60 for i in range(5)]
    rows = query(binary, graph, "matrix", **{**base, "departures_s": departures})
    ps = [10, 50, 90]
    summary = query(
        binary,
        graph,
        "matrix",
        **base,
        sampling={"window_minutes": 5, "percentiles": ps},
    )
    if [r["departure_s"] for r in rows] != departures or [
        r["percentile"] for r in summary
    ] != ps:
        raise ValueError("matrix row order changed")
    if [r["minutes"] for r in summary] != [[12, 32], [14, 34], [None, None]]:
        raise ValueError("review the example percentiles")
    if [r["minutes"] for r in rows] != [
        [15, 35],
        [14, 34],
        [13, 33],
        [12, 32],
        [None, None],
    ]:
        raise ValueError("review the five departures in the guide")
    marks = [
        text(24, 36, "Departure", "head", "start"),
        text(224, 36, "X", "head"),
        text(325, 36, "B", "head"),
        path("M24 50H375", "#8293a0", 1.3),
    ]

    def values(x: int, y: int, row: Record) -> None:
        for i, minutes in enumerate(row["minutes"]):
            center = x + 101 * i
            color = "#eff2f5" if minutes is None else ["#d9efed", "#acdcd7"][i]
            marks.append(
                f'<rect x="{center - 49}" y="{y - 27}" width="98" height="39" fill="{color}"/>'
            )
            marks.append(text(center, y, "—" if minutes is None else str(minutes)))

    for i, r in enumerate(rows):
        clock = r["departure_s"]
        y = 86 + i * 42
        marks.append(
            text(24, y, f"{clock // 3600:02d}:{clock // 60 % 60:02d}", "", "start")
        )
        values(224, y, r)
    # Align both X and B columns when the tables stack.
    column = 794 if narrow else 773
    marks.extend(
        [
            '<g transform="translate(-570 308)">' if narrow else "<g>",
            text(594, 36, "Percentile", "head", "start"),
            text(column, 36, "X", "head"),
            text(column + 101, 36, "B", "head"),
            path(f"M594 50H{column + 151}", "#8293a0", 1.3),
        ]
    )
    for i, r in enumerate(summary):
        y = 86 + i * (42 if narrow else 84)
        p = r["percentile"]
        rank = math.ceil(len(rows) * p / 100)
        for k, minutes in enumerate(r["minutes"]):
            ordered = sorted(
                (s["minutes"][k] for s in rows),
                key=lambda t: math.inf if t is None else t,
            )
            if ordered[rank - 1] != minutes:
                raise ValueError("independent nearest-rank check failed")
        marks.extend(
            [text(596, y, f"P{p}", "", "start"), text(687, y, f"#{rank}", "key")]
        )
        values(column, y, r)
    marks.append("</g>")
    if narrow:
        marks.extend(
            [
                text(199, 301, "Sort each destination column", "key"),
                path("M24 513H375", "#b4c1ca"),
                text(24, 544, "X · Transfer", "key", "start"),
                text(375, 544, "B · Bravo", "key", "end"),
                text(24, 577, "Whole minutes", "key", "start"),
                text(375, 577, "—  No trip", "key", "end"),
            ]
        )
    else:
        marks.extend(
            [
                text(480, 134, "Sort each", "key"),
                text(480, 158, "column", "key"),
                path("M409 184H551M540 174l11 10-11 10", TEAL, 2.4),
                path("M24 284H925", "#b4c1ca"),
                text(24, 315, "X · Transfer", "key", "start"),
                text(193, 315, "B · Bravo", "key", "start"),
                text(594, 315, "Whole minutes", "key", "start"),
                text(925, 315, "—  No trip", "key", "end"),
            ]
        )
    return svg(
        "Five departures and three travel-time percentiles",
        "Alpha to Transfer and Bravo takes 15 and 35 minutes at 07:55, one minute less at each start through 07:58 and becomes unreachable at 07:59. Ranks one, three and five give 12 and 32, 14 and 34, then two missing times.",
        400 if narrow else 950,
        601 if narrow else 338,
        marks,
    )


def weight(kind: str, t: float) -> float:
    """Independent formulae for the displayed 0 to 60 minute domain."""
    if kind == "step":
        return float(t < 1800)
    if kind == "linear":
        return min(1.0, max(0.0, 1 - (t - 1200 + 0.5) / 1200))
    if kind == "exponential":
        return math.exp(-math.log(2) * t / 1800)
    if kind == "fixed_exponential":
        return math.exp(-0.001 * t)
    if kind == "logistic":
        scale = math.pi / (math.sqrt(3) * 600)
        return (1 + math.exp(-1800 * scale)) / (1 + math.exp((t - 1800) * scale))
    raise ValueError(kind)


def curves(binary: Path, graph: Path, base: Record, narrow: bool) -> str:
    """Plot theoretical weights and locate two actual accessibility scores."""
    settings: list[tuple[str, str, Record]] = [
        ("Step", "30 min", {"kind": "step"}),
        ("Linear", "20 min ramp", {"kind": "linear", "width_minutes": 20}),
        (
            "Logistic",
            "SD 10 min",
            {"kind": "logistic", "standard_deviation_minutes": 10},
        ),
        ("Exponential", "30 min half-life", {"kind": "exponential"}),
        ("Fixed rate", "0.001 / s", {"kind": "fixed_exponential", "rate": 0.001}),
    ]
    marks = []
    for i, (name, subtitle, decay) in enumerate(settings):
        kind = str(decay["kind"])
        rows = query(
            binary,
            graph,
            "accessibility",
            query=base,
            opportunities=[[1, 0], [0, 1]],
            cutoffs=[0 if kind == "fixed_exponential" else 30],
            decay=decay,
        )
        y0, x0 = divmod(i, 2 if narrow else len(settings))
        marks.extend(
            [
                f'<g transform="translate({36 + x0 * 198} {y0 * 255})">',
                text(74, 34, name),
                text(74, 59, subtitle, "key"),
                path("M0 85H148 M0 141H148 M74 85V197", "#d4dce1"),
                path("M0 85V197H148", "#718493", 1.3),
            ]
        )
        if x0 == 0:
            marks.extend(
                [text(-12, 91, "1", "key", "end"), text(-12, 203, "0", "key", "end")]
            )
        for tick in (0, 30, 60):
            marks.append(text(74 * tick // 30, 224, str(tick), "key"))
        points = (
            "M0 85H74V197H148"
            if kind == "step"
            else "M"
            + " ".join(
                f"{148 * t / 3600:.1f},{197 - 112 * weight(kind, t):.1f}"
                for t in range(0, 3601, 60)
            )
        )
        marks.append(path(points, TEAL, 3.2))
        for t, r in zip((900, 2100), rows, strict=True):
            actual = r["values"][0]
            if not math.isclose(actual, weight(kind, t), abs_tol=1e-10):
                raise ValueError(f"{kind} disagrees with the analytical weight")
            x = 148 * t / 3600
            y = 197 - 112 * actual
            if t == 900:
                marks.append(
                    f'<circle cx="{x:.1f}" cy="{y:.1f}" r="6" fill="{INK}" stroke="white" stroke-width="1.5"/>'
                )
            else:
                marks.append(
                    f'<rect x="{x - 6:.1f}" y="{y - 6:.1f}" width="12" height="12" fill="{RUST}" stroke="white" stroke-width="1.5"/>'
                )
        marks.append("</g>")
    if narrow:
        marks.extend(
            [
                text(235, 576, "Travel time", "key", "start"),
                text(235, 599, "in minutes", "key", "start"),
                f'<circle cx="241" cy="650" r="6" fill="{INK}"/>',
                text(258, 656, "X · 15 min", "", "start"),
                f'<rect x="235" y="686" width="12" height="12" fill="{RUST}"/>',
                text(258, 699, "B · 35 min", "", "start"),
            ]
        )
    else:
        marks.extend(
            [
                text(36, 273, "Travel time (min)", "key", "start"),
                f'<circle cx="430" cy="266" r="6" fill="{INK}"/>',
                text(447, 273, "Transfer · 15 min", "key", "start"),
                f'<rect x="719" y="260" width="12" height="12" fill="{RUST}"/>',
                text(742, 273, "Bravo · 35 min", "key", "start"),
            ]
        )
    return svg(
        "Weight of one opportunity as travel time rises",
        "A thirty-minute cutoff counts Transfer once and Bravo zero times under the step rule. Linear and logistic transitions give Bravo a partial weight. Exponential uses the cutoff as half-life. Fixed exponential uses a rate per second.",
        418 if narrow else 990,
        760 if narrow else 296,
        marks,
    )


def example_graph(binary: Path, folder: Path, feed: str) -> Path:
    folder.mkdir()
    graph = folder / "demo.viafold"
    for name in ("grid.osm.pbf", feed):
        shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
    subprocess.run([binary, "build", folder, graph], check=True)
    return graph


def frequency(binary: Path, _graph: Path, base: Record, narrow: bool) -> str:
    """Compare two wait policies and a timetable on the same pair of stops."""
    with tempfile.TemporaryDirectory() as work:
        headways = example_graph(binary, Path(work) / "headways", "headway_dwell.zip")
        scheduled = example_graph(
            binary, Path(work) / "scheduled", "frequency_dwell.zip"
        )
        cases = [
            ("Half headway", headways, "half_headway", 150),
            ("Full headway", headways, "full_headway", 300),
            ("Scheduled", scheduled, None, 299),
        ]
        rows = []
        for label, network, rule, wait in cases:
            (result,) = query(
                binary,
                network,
                "route",
                date=base["date"],
                origin=base["origins"][0],
                destination=base["destinations"][0],
                at_s=28_800,
                limits=base["limits"],
                allow_estimates=rule is not None,
                policy={"board_slack_s": 0, "frequency_wait": rule or "full_headway"},
            )
            trip = result["candidate"]
            access_leg, ride, last = trip["journey"]["legs"]
            if (
                trip["estimated"] != (rule is not None)
                or ride["quality"].get("frequency_wait") != rule
                or access_leg["durationSeconds"] != 1
                or ride["durationSeconds"] != 600
                or last["durationSeconds"] != 1
                or trip["arrival_s"] != 28_802 + wait + 600
            ):
                raise ValueError("review the example frequency waits")
            rows.append((label, wait, ride["departureTime"], last["arrivalTime"]))

    # Bars begin after access. Their two sections are proportional to
    # waiting time and riding time. Arrival clocks also include egress.
    left, span, right = (24, 380, 404) if narrow else (223, 510, 935)
    marks = [text(24, 34, "At the stop at 08:00:01", "head", "start")]
    if not narrow:
        marks.extend(
            [
                text(24, 78, "Service", "key", "start"),
                text(left, 78, "Wait", "key", "start"),
                text(left + span // 2, 78, "Ride · 10 min", "key"),
                text(right, 78, "Arrival after walk", "key", "end"),
            ]
        )
    for i, (name, wait, board, arrival) in enumerate(rows):
        y = 124 + i * (132 if narrow else 84)
        start = left + span * wait / 900
        end = start + span * 600 / 900
        marks.append(text(24, y - 45 if narrow else y + 6, name, "label", "start"))
        marks.append(text(right, y - 45 if narrow else y + 6, arrival, "label", "end"))
        marks.extend(
            [
                f'<path d="M{left} {y}H{start:.2f}" fill="none" stroke="{RUST}" stroke-width="4" stroke-dasharray="6 4"/>',
                path(f"M{start:.2f} {y}H{end:.2f}", TEAL, 7),
                f'<circle cx="{start:.2f}" cy="{y}" r="6" stroke="{TEAL}" stroke-width="3" fill="white"/>',
                f'<circle cx="{end:.2f}" cy="{y}" r="6" fill="{TEAL}"/>',
                text(round((left + start) / 2), y - 12, f"{wait} s", "key"),
                text(round(start), y + 31, board),
            ]
        )
        if narrow:
            marks.append(text(round((start + end) / 2), y - 12, "Ride · 10 min", "key"))
    if narrow:
        marks.append(
            text(24, 466, "Arrival includes the last 1 s walk.", "key", "start")
        )
    return svg(
        "A five-minute headway and a scheduled departure",
        "Ready at 08:00:01. Estimated waits of 150 and 300 seconds give arrivals at 08:12:32 and 08:15:02. The scheduled wait is 299 seconds, arriving at 08:15:01.",
        428 if narrow else 960,
        488 if narrow else 348,
        marks,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="Local Viafold CLI")
    parser.add_argument(
        "--write",
        action="store_true",
        help="Update generated diagrams and the dark palette in docs/assets",
    )
    args = parser.parse_args()
    base = json.loads((ROOT / "examples/transfer.ndjson").read_text().splitlines()[0])
    del base["op"]
    base["departures_s"] = base["departures_s"][:1]
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as work:
        graph = example_graph(binary, Path(work) / "transfer", "fixture.zip")
        rides = check_execution(binary, graph, base)
        (info,) = query(binary, graph, "info")
        for narrow in (False, True):
            verify_asset("inputs", narrow, args.write, inputs(info, rides, narrow))
        for name, draw in [
            ("access", access),
            ("reach", coverage),
            ("window", window),
            ("decay", curves),
            ("frequency", frequency),
        ]:
            for narrow in (False, True):
                verify_asset(
                    name, narrow, args.write, draw(binary, graph, base, narrow)
                )
    for name in (
        "network",
        "adjacency",
        "station",
        "fleet",
        "assignment",
        "transfer",
        "compose",
    ):
        for narrow in (False, True):
            verify_asset(name, narrow, args.write)


if __name__ == "__main__":
    main()
