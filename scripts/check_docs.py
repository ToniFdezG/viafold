"""Verify repository-local documentation links, headings and diagram metadata."""

import re
from pathlib import Path
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
FENCES = re.compile(r"^~~~.*?^~~~|^```.*?^```", re.MULTILINE | re.DOTALL)
LINK = re.compile(r"!?\[[^\]]*\]\(([^ )]+)(?: [^)]*)?\)|<(?:img|a) [^>]*(?:src|href)=\"([^\"]+)\"")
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
    text = FENCES.sub("", path.read_text(encoding="utf-8"))
    count = 0
    for hit in LINK.finditer(text):
        value = hit[1] or hit[2]
        uri = urlsplit(value)
        if uri.scheme in ("https", "http", "mailto"):
            continue
        target = (path.parent / unquote(uri.path)).resolve() if uri.path else path
        if uri.scheme or uri.netloc or not target.is_relative_to(ROOT) or not target.exists():
            raise ValueError(f"{path.name} has an invalid local link {value}")
        if uri.fragment and target.suffix == ".md":
            if unquote(uri.fragment) not in headings(target.read_text(encoding="utf-8")):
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
    for ref in root.get("aria-labelledby", "").split():
        if ref not in ids:
            raise ValueError(f"{path.name} is missing {ref}")


def main() -> None:
    pages = sorted([*ROOT.glob("*.md"), *(ROOT / "docs").rglob("*.md")])
    count = sum(check_page(page) for page in pages)
    diagrams = sorted((ROOT / "docs").rglob("*.svg"))
    for path in diagrams:
        check_diagram(path)
    print(f"Checked {count} local links in {len(pages)} documents and {len(diagrams)} diagrams.")


if __name__ == "__main__":
    main()
