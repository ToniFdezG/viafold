"""Check citation identity, issue forms and the offline support example."""

from importlib import import_module
from pathlib import Path
import sys
import tempfile
from typing import Any

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_first_use import RELEASE
from check_wheel import ROOT, run_block, skill_examples
from release_metadata import REPO

SECURITY = f"{REPO}/security/advisories/new"


def read_yaml(path: Path) -> dict[str, Any]:
    value = import_module("yaml").safe_load(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError(f"Expected a mapping in {path.name}")
    return value


def check_forms(folder: Path) -> None:
    contacts = read_yaml(folder / "config.yml")["contact_links"]
    if SECURITY not in {link["url"] for link in contacts}:
        raise ValueError("Missing private reporting channel")
    for filename, required in (
        ("problem.yml", {"version", "reproduce", "expected", "observed"}),
        ("question.yml", {"goal"}),
    ):
        form = read_yaml(folder / filename)
        warning, *fields = form["body"]
        if (
            warning["type"] != "markdown"
            or SECURITY not in warning["attributes"]["value"]
        ):
            raise ValueError("Warn about public disclosure before collecting details")
        if len({item["id"] for item in fields}) != len(fields):
            raise ValueError("Duplicate issue form field")
        if len({item["attributes"]["label"] for item in fields}) != len(fields):
            raise ValueError("Duplicate issue form label")
        mandatory = {
            item["id"]
            for item in fields
            if item.get("validations", {}).get("required") is True
        }
        if not required <= mandatory:
            raise ValueError("Missing reproduction details")


def main() -> None:
    citation = read_yaml(ROOT / "CITATION.cff")
    for key, expected in {
        "commit": RELEASE.revision,
        "version": RELEASE.version,
        "repository-code": REPO,
        "url": f"{REPO}/releases/tag/v{RELEASE.version}",
    }.items():
        if citation[key] != expected:
            raise ValueError(f"Citation differs from the published release in {key}")
    check_forms(ROOT / ".github/ISSUE_TEMPLATE")
    page = (ROOT / "SUPPORT.md").read_text(encoding="utf-8")
    [(example, expected)] = skill_examples(page, 1)
    with tempfile.TemporaryDirectory() as work:
        run_block(example, expected, Path(work))
    print("Verified the citation, reporting forms and offline support example.")


if __name__ == "__main__":
    main()
