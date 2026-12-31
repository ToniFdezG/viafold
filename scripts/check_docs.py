"""Verify repository-local documentation links, headings and diagram metadata."""

import csv
import json
import re
from zipfile import ZipFile
from pathlib import Path
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
FENCES = re.compile(r"^~~~.*?^~~~|^```.*?^```", re.MULTILINE | re.DOTALL)
LINK = re.compile(
    r"!?\[[^\]]*\]\(([^ )]+)(?: [^)]*)?\)|<(?:img|source|a) [^>]*(?:src|srcset|href)=\"([^\"]+)\""
)
SVG = "{http://www.w3.org/2000/svg}"


def headings(doc: str) -> set[str]:
    """GitHub-style anchors for the simple headings used in this repository."""
    result = set()
    for title in re.findall(r"^#{1,6}\s+(.+)$", FENCES.sub("", doc), re.MULTILINE):
        base = re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-")
        anchor = base
        i = 1
        while anchor in result:
            anchor = f"{base}-{i}"
            i += 1
        result.add(anchor)
    return result


def check_page(path: Path) -> int:
    text = path.read_text(encoding="utf-8")
    if path.suffix == ".ipynb":
        text = "\n".join(
            "".join(cell["source"])
            for cell in json.loads(text)["cells"]
            if cell["cell_type"] == "markdown"
        )
    text = FENCES.sub("", text)
    count = 0
    for hit in LINK.finditer(text):
        value = hit[1] or hit[2]
        # Portable skills and notebooks link to the manual outside a checkout.
        base = path.parent
        manual = "https://github.com/ToniFdezG/viafold/blob/main/"
        portable = path.suffix == ".ipynb" or path.is_relative_to(ROOT / "skills")
        if portable and value.startswith(manual):
            base = ROOT
            value = value.removeprefix(manual)
        uri = urlsplit(value)
        if uri.scheme in ("https", "http", "mailto"):
            continue
        target = (base / unquote(uri.path)).resolve() if uri.path else path
        if (
            uri.scheme
            or uri.netloc
            or not target.is_relative_to(ROOT)
            or not target.exists()
        ):
            raise ValueError(f"{path.name} has an invalid local link {value}")
        if uri.fragment and target.suffix == ".md":
            if unquote(uri.fragment) not in headings(
                target.read_text(encoding="utf-8")
            ):
                raise ValueError(f"{path.name} has an invalid heading link {value}")
        count += 1
    return count


def check_diagram(path: Path) -> None:
    root = ElementTree.parse(path).getroot()
    if root.tag != SVG + "svg" or not root.get("viewBox"):
        raise ValueError(f"{path.name} must be a scalable SVG")
    for tag in ("title", "desc"):
        if not (root.findtext(SVG + tag) or "").strip():
            raise ValueError(f"{path.name} needs a {tag} element")
    ids = set()
    for node in root.iter():
        key = node.get("id")
        if key and key in ids:
            raise ValueError(f"{path.name} has duplicate element {key}")
        if key:
            ids.add(key)
        if node.tag in (SVG + "image", SVG + "script", SVG + "foreignObject"):
            raise ValueError(f"{path.name} should use only static diagram primitives")
    names = root.get("aria-labelledby", "").split()
    if root.get("role") != "img" or not names:
        raise ValueError(f"{path.name} needs a programmatic label")
    for ref in names:
        if ref not in ids:
            raise ValueError(f"{path.name} is missing {ref}")


def check_timetable(narrow: bool) -> None:
    """Compare every plotted stop and event time with the scheduled fixture."""
    name = "transfer-narrow.svg" if narrow else "transfer.svg"
    svg = ElementTree.parse(ROOT / "docs/assets" / name)
    time, stop = ("y", "x") if narrow else ("x", "y")
    labels = {node.text: node for node in svg.iter(SVG + "text")}
    # Clock labels in the narrow plot sit six units below their time.
    times = {
        label: int(node.attrib[time]) - (6 if narrow else 0)
        for label, node in labels.items()
        if label and re.fullmatch(r"[0-9]{2}:[0-9]{2}", label)
    }
    dots = {
        (int(n.attrib[f"c{time}"]), int(n.attrib[f"c{stop}"]))
        for n in svg.iter(SVG + "circle")
    }
    with ZipFile(ROOT / "tests/fixtures/fixture.zip") as archive:

        def table(name: str) -> "csv.DictReader[str]":
            return csv.DictReader(archive.read(f"{name}.txt").decode().splitlines())

        stops = {row["stop_id"]: row["stop_name"] for row in table("stops")}
        for row in table("routes"):
            if row["route_short_name"] not in labels:
                raise ValueError("Missing route label in the transfer diagram")
        expected = set()
        for row in table("stop_times"):
            station = labels[stops[row["stop_id"]]]
            # Wide labels use a baseline seven units below the stop line.
            position = int(station.attrib[stop]) - (0 if narrow else 7)
            for key in ("arrival_time", "departure_time"):
                expected.add((times[row[key][:5]], position))
        if expected != dots:
            raise ValueError("Diagram events and timetable disagree")


def main() -> None:
    for narrow in (False, True):
        check_timetable(narrow)
    pages = sorted([*ROOT.glob("*.md"), *(ROOT / "docs").rglob("*.md")])
    pages.extend((ROOT / "tests").rglob("*.md"))
    pages.extend((ROOT / "skills").rglob("*.md"))
    pages.extend((ROOT / "examples").glob("*.ipynb"))
    count = sum(check_page(page) for page in pages)
    diagrams = sorted((ROOT / "docs").rglob("*.svg"))
    for path in diagrams:
        check_diagram(path)
    print(
        f"Checked {count} local links in {len(pages)} documents. Diagrams checked: {len(diagrams)}."
    )


if __name__ == "__main__":
    main()
