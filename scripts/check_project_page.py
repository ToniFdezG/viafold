"""Check preview or distribution metadata against the reviewed source."""

import argparse
import re
import sys
import tomllib
import zipfile
from email.parser import BytesHeaderParser
from html.parser import HTMLParser
from importlib import import_module
from pathlib import Path
from urllib.parse import unquote, urlsplit

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_docs import headings
from check_wheel import ROOT, demonstration, project_page
from release_metadata import REPO, Release, classifiers

RAW = "https://raw.githubusercontent.com/ToniFdezG/viafold"
CI = REPO + "/actions/workflows/ci.yml"
BADGES = {
    "https://img.shields.io/github/actions/workflow/status/ToniFdezG/viafold/ci.yml?branch=main",
    "https://img.shields.io/badge/license-MIT-007ec6",
    "https://img.shields.io/badge/Python-3.11%2B-007ec6",
}
EXTERNAL = {
    REPO,
    REPO + "/issues",
    REPO + "/commit/bb26fa3abf3a656685ecb961fa8911b1527ae217",
    CI,
    "https://docs.astral.sh/uv/",
}


def check_target(url: str, revision: str) -> None:
    """Check links in shallow checkouts without requesting remote resources."""
    if url in EXTERNAL or url in BADGES or url == f"{REPO}/tree/{revision}/examples":
        return
    for base in (f"{REPO}/blob/{revision}/", f"{RAW}/{revision}/"):
        if url.startswith(base):
            rest = urlsplit(url[len(base) :])
            item = Path(unquote(rest.path))
            path = (ROOT / item).resolve()
            if (
                rest.netloc
                or rest.scheme
                or rest.query
                or item.is_absolute()
                or ".." in item.parts
                or not path.is_relative_to(ROOT)
                or not path.is_file()
            ):
                break
            if rest.fragment and (
                item.suffix != ".md"
                or rest.fragment not in headings(path.read_text(encoding="utf-8"))
            ):
                break
            return
    raise ValueError(f"Unverified or unpinned project link {url}")


class Page(HTMLParser):
    """Read the content that survives Markdown conversion and sanitization."""

    def __init__(self) -> None:
        super().__init__()
        self.links: set[str] = set()
        self.images: set[str] = set()
        self.titles: list[tuple[str, str]] = []
        self.blocks: list[tuple[str, str]] = []
        self.cells: list[str] = []
        self.badge_rows: set[int] = set()
        self._paragraph = 0
        self._anchor = ""
        self.method_links: list[str] = []
        self._in_cell = False
        self._text = ""
        self._language = ""

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        attributes = {key: value or "" for key, value in attrs}
        if tag == "a":
            self._anchor = attributes.get("href", "")
            self.links.add(self._anchor)
            if self._in_cell:
                self.method_links.append(self._anchor)
        elif tag == "p":
            self._paragraph += 1
        elif tag == "img":
            source = attributes.get("src", "")
            if not attributes.get("alt", "").strip() or not source:
                raise ValueError("Missing image source or text alternative")
            if source in BADGES:
                if not self._anchor:
                    raise ValueError("Badges must link to their evidence")
                self.badge_rows.add(self._paragraph)
            self.images.add(source)
        elif tag in ("pre", "h1", "h2", "td"):
            self._text = ""
            self._in_cell = tag == "td"
            self._language = attributes.get("lang", "")

    def handle_data(self, data: str) -> None:
        self._text += data

    def handle_endtag(self, tag: str) -> None:
        if tag == "a":
            self._anchor = ""
        elif tag in ("h1", "h2"):
            self.titles.append((tag, self._text))
        elif tag == "pre":
            self.blocks.append((self._language, self._text))
        elif tag == "td":
            self.cells.append(self._text)
            self._in_cell = False


def verify_rendered(
    source: str, html: str, revision: str, *, release: Release | None = None
) -> None:
    page = Page()
    page.feed(html)
    page.close()
    expected_titles = [
        (f"h{len(marks)}", title)
        for marks, title in re.findall(r"^(#{1,2}) (.+)$", source, re.MULTILINE)
    ]
    if (
        page.titles != expected_titles
        or len(page.titles) < 7
        or page.titles[0] != ("h1", "Viafold")
    ):
        raise ValueError("Missing or altered heading")
    if (
        len(page.cells) != 21
        or page.cells[1::3]
        != [
            "matrix()",
            "route()",
            "reach()",
            "accessibility()",
            "assign()",
            "fleet()",
            "export_matrix()",
        ]
        or not all(page.cells)
    ):
        raise ValueError("Check the questions, methods and units table")
    examples = f"{REPO}/blob/{revision}/examples/"
    if len(page.method_links) != 7 or not all(
        href.startswith(examples) and href.endswith(".py") for href in page.method_links
    ):
        raise ValueError("Link every calculation to a Python example")
    if page.blocks != demonstration(source, release=release):
        raise ValueError("The rendered code or output differs from the wheel")
    if any(len(line) > 33 for _, block in page.blocks for line in block.splitlines()):
        raise ValueError("Review long example lines at a 320 pixel viewport")
    if page.blocks[1][1] != (ROOT / "examples/first_matrix.py").read_text(
        encoding="utf-8"
    ):
        raise ValueError("The first example has drifted")
    expected = {
        f"{RAW}/{revision}/docs/assets/{name}"
        for name in (
            "viafold.png",
            "inputs-narrow.svg",
            "transfer-narrow.svg",
            "reach-narrow.svg",
        )
    }
    if page.images != BADGES | expected or len(page.badge_rows) != 1:
        raise ValueError("Expected the logo, three diagrams and one row of badges")
    for url in page.links | page.images:
        if not url.startswith("#user-content-"):
            check_target(url, revision)
    for url in re.findall(r"https://[^\s)\"]+", source):
        if url not in page.links | page.images:
            raise ValueError("A link was lost during rendering")


def check(wheel: Path, *, release: Release | None = None) -> None:
    source = project_page(wheel, release=release)
    project = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))[
        "project"
    ]
    with zipfile.ZipFile(wheel) as package:
        (name,) = (n for n in package.namelist() if n.endswith(".dist-info/METADATA"))
        headers = BytesHeaderParser().parsebytes(package.read(name))
    urls = project["urls"]
    if release:
        urls = {key: release.pin(url) for key, url in urls.items()}
        if headers.get_all("Version") != [release.version]:
            raise ValueError("Check the distribution version")
    match = re.fullmatch(
        re.escape(REPO) + r"/tree/([a-f0-9]{40})/examples", urls["Examples"]
    )
    if (
        not match
        or not {"API", "Documentation", "Release notes", "Issues", "Source"}
        <= urls.keys()
    ):
        raise ValueError("Incomplete project URLs or unpinned examples")
    for url in urls.values():
        check_target(
            url.replace(f"{REPO}/blob/main/", f"{REPO}/blob/{match[1]}/"), match[1]
        )
    if (
        headers.get_all("Name") != [project["name"]]
        or headers.get_all("Summary") != [project["description"]]
        or headers.get_all("Requires-Python") != [project["requires-python"]]
        or headers.get_all("Requires-Dist", []) != project["dependencies"]
        or headers.get_all("License-Expression") != [project["license"]]
        or not headers.get("Description-Content-Type", "").startswith("text/markdown")
        or headers.get("Keywords") != ",".join(project["keywords"])
        or sorted(headers.get_all("Classifier", []))
        != sorted(classifiers(project["classifiers"], release))
        or sorted(headers.get_all("Project-URL", []))
        != sorted(f"{k}, {v}" for k, v in urls.items())
    ):
        raise ValueError("Check the preview guard, metadata and description type")
    html = import_module("readme_renderer.markdown").render(source)
    if not html:
        raise ValueError("PyPI Markdown did not render")
    verify_rendered(source, html, match[1], release=release)
    print(
        "Verified the rendered wheel description and links against local documentation."
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("wheel", type=Path)
    parser.add_argument("--distribution-revision", type=Release, metavar="COMMIT")
    args = parser.parse_args()
    check(args.wheel, release=args.distribution_revision)
