"""Read the plotted values back from both layouts of the technical diagrams."""

import csv
import re
import unittest
from collections import Counter
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "docs" / "assets"
SVG = "{http://www.w3.org/2000/svg}"


def rows(feed: str, table: str) -> list[dict[str, str]]:
    with ZipFile(ROOT / "tests" / "fixtures" / f"{feed}.zip") as archive:
        data = archive.read(f"{table}.txt").decode("utf-8")
    return list(csv.DictReader(data.splitlines()))


def minute(clock: str) -> int:
    hour, minutes, seconds = map(int, clock.split(":"))
    if seconds:
        raise ValueError(f"{clock} is off the fleet chart's minute grid")
    return (hour - 8) * 60 + minutes


class Diagrams(unittest.TestCase):
    def test_mobile_sources_and_text_alternatives(self) -> None:
        used: set[Path] = set()
        for page in [*ROOT.glob("*.md"), *(ROOT / "docs").rglob("*.md")]:
            for picture in re.findall(
                r"<picture>(.*?)</picture>", page.read_text(), re.DOTALL
            ):
                (source,) = re.findall(r'<source [^>]*srcset="([^"]+)"', picture)
                (image,) = re.findall(r'<img [^>]*src="([^"]+)"', picture)
                self.assertRegex(picture, r'<img [^>]*alt="[^"]*\w[^"]*"')
                self.assertEqual(source, image.removesuffix(".svg") + "-narrow.svg")
                used.update((page.parent / name).resolve() for name in (source, image))
        self.assertEqual(used, set(ASSETS.glob("*.svg")))

    def test_compose_endpoints(self) -> None:
        proxy = (ROOT / "docker" / "nginx.conf").read_text()
        (public,) = re.findall(r'if \(\$http_host != "([^"]+)"\)', proxy)
        (upstream,) = re.findall(r"server (127\.0\.0\.1:[0-9]+);", proxy)
        self.assertIn(f"listen {public.split(':')[1]} ssl;", proxy)
        self.assertIn(f"proxy_set_header Host {upstream};", proxy)
        for suffix in ("", "-narrow"):
            diagram = ET.parse(ASSETS / f"compose{suffix}.svg")
            labels = {node.text for node in diagram.iter(SVG + "text")}
            self.assertIn(public, labels)
            self.assertIn(upstream, labels)

    def test_graph_inputs_place_the_stops_at_their_street_crossings(self) -> None:
        stops = rows("fixture", "stops")
        trips = rows("fixture", "trips")
        for suffix in ("", "-narrow"):
            diagram = ET.parse(ASSETS / f"inputs{suffix}.svg")
            graph = diagram.find(".//*[@id='joined']")
            assert graph is not None
            self.assertEqual(len(graph.findall(f"{SVG}line")), 22)
            circles = graph.findall(f"{SVG}circle")
            self.assertEqual(len(circles), len(stops))
            x, y = zip(
                *((int(c.attrib["cx"]), int(c.attrib["cy"])) for c in circles),
                strict=True,
            )
            for index, stop in enumerate(stops):
                fraction_east = (float(stop["stop_lon"]) + 77.05) / 0.02
                fraction_north = (float(stop["stop_lat"]) - 38.9) / 0.01
                self.assertAlmostEqual(
                    x[index], min(x) + fraction_east * (max(x) - min(x))
                )
                self.assertAlmostEqual(
                    y[index], max(y) - fraction_north * (max(y) - min(y))
                )
                self.assertIn(stop["stop_name"], list(graph.itertext()))
            for trip in trips:
                self.assertIn(trip["route_id"], list(diagram.getroot().itertext()))
            self.assertIn("446 directed edges", list(diagram.getroot().itertext()))

    def test_reverse_iterator_from_directed_pairs(self) -> None:
        segments = [(0, 1), (1, 2), (1, 3), (1, 1)]
        edges = [edge for u, v in segments for edge in ((u, v), (v, u))]
        offsets = [0]
        outgoing: list[int] = []
        for vertex in range(4):
            outgoing.extend(e for e, (start, _) in enumerate(edges) if start == vertex)
            offsets.append(len(outgoing))
        incoming = [e for e, (_, end) in enumerate(edges) if end == 1]
        stored = 4 * (len(offsets) + len(outgoing))
        for name in ("adjacency", "adjacency-narrow"):
            svg = ET.parse(ASSETS / f"{name}.svg")
            for group, values in (
                ("offsets", offsets),
                ("outgoing", outgoing),
                ("incoming", incoming),
            ):
                cells = svg.findall(f".//*[@id='{group}']/{SVG}text")
                cells.sort(key=lambda c: float(c.attrib["x"]))
                self.assertEqual([cell.text for cell in cells], list(map(str, values)))
            self.assertIn(f"{stored} bytes", " ".join(svg.getroot().itertext()))

    def test_station_paths(self) -> None:
        paths = rows("pathways", "pathways")
        for name in ("station", "station-narrow"):
            svg = ET.parse(ASSETS / f"{name}.svg")
            labels = [node.text for node in svg.iter(SVG + "text") if node.text]
            for row in paths:
                if not row["traversal_time"]:
                    continue
                for field in ("from_stop_id", "to_stop_id"):
                    self.assertIn(row[field], labels)
                cost = row["traversal_time"] + " s"
                self.assertIn(cost, [s.split(" · ")[-1] for s in labels])

    def test_fleet_bars_and_active_vehicles(self) -> None:
        calls = rows("fleet", "stop_times")
        # From the 60 s / 35 m case verified by examples/service.rs.
        vehicles = {"T1": 1, "T2": 1, "T3": 2, "T4": 3, "T5": 3, "T6": 3}
        for name in ("fleet", "fleet-narrow"):
            svg = ET.parse(ASSETS / f"{name}.svg")
            labels = {n.text: n.attrib for n in svg.iter(SVG + "text")}
            origin = float(labels["08:00"]["x"])
            scale = (float(labels["09:00"]["x"]) - origin) / 60
            events: Counter[int] = Counter()
            bars = {
                n.attrib["id"]: n.attrib
                for n in svg.iter(SVG + "rect")
                if "id" in n.attrib
            }
            self.assertEqual(bars.keys(), vehicles.keys())
            for trip, bar in bars.items():
                stops = [row for row in calls if row["trip_id"] == trip]
                start = minute(stops[0]["departure_time"])
                finish = minute(stops[-1]["arrival_time"])
                events[start] += 1
                events[finish] -= 1
                self.assertEqual(float(bar["x"]), origin + start * scale)
                self.assertEqual(float(bar["width"]), (finish - start) * scale)
                row = ("V" if "narrow" in name else "Vehicle ") + str(vehicles[trip])
                self.assertEqual(labels[trip]["y"], labels[row]["y"])
                self.assertLess(float(bar["y"]), float(labels[row]["y"]))
                self.assertGreater(
                    float(bar["y"]) + float(bar["height"]), float(labels[row]["y"])
                )

            line = svg.find(".//*[@id='running']")
            assert line is not None
            profile = [
                (float(x), float(y))
                for x, y in re.findall(r"H([\d.]+)V([\d.]+)", line.attrib["d"])
            ]
            count = 0
            expected = []
            for at, delta in sorted(events.items()):
                count += delta
                # Tick labels sit six units below the corresponding grid line.
                expected.append(
                    (origin + at * scale, float(labels[str(count)]["y"]) - 6)
                )
            self.assertEqual(profile, expected)
