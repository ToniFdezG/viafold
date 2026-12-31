"""Check exact registry versions and pinned GitHub actions against public advisories."""

from collections.abc import Callable, Iterable, Iterator
from importlib import import_module
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib
from typing import Any
from urllib.parse import urlencode

ROOT = Path(__file__).resolve().parents[1]
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
VERSION = r"[0-9]+\.[0-9]+\.[0-9]+"
PIN = re.compile(
    r"^\s*(?:-\s*)?uses:\s+([\w.-]+/[\w.-]+(?:/[\w.-]+)*)@([a-f0-9]{40})"
    rf"\s+# (v{VERSION})\s*$",
    re.MULTILINE | re.ASCII,
)
Fetch = Callable[[str], Any]


def github(endpoint: str) -> Any:
    """Fixed host and read-only GET. Never echo remote text or credentials."""
    reply = subprocess.run(
        ["gh", "api", "--hostname", "github.com", endpoint],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        check=True,
        timeout=30,
    )
    return json.loads(reply.stdout)


def crates(lock: Path) -> set[str]:
    result = set()
    for package in tomllib.loads(lock.read_text(encoding="utf-8"))["package"]:
        name, version = package["name"], package["version"]
        if "source" not in package and name in ("viafold", "viafold-kernel"):
            continue
        if (
            package.get("source") != REGISTRY
            or not re.fullmatch(r"[A-Za-z0-9_-]+", name)
            or not re.fullmatch(VERSION + r"(?:[-+][A-Za-z0-9.+-]+)?", version)
        ):
            raise ValueError("unreviewed Rust source or version")
        result.add(f"{name}@{version}")
    if not result:
        raise ValueError("no locked crates")
    return result


def build_tools(project: Path) -> set[str]:
    config = tomllib.loads(project.read_text(encoding="utf-8"))
    if config["project"]["dependencies"] or config["project"].get(
        "optional-dependencies"
    ):
        raise ValueError("include resolved Python dependencies before shipping them")
    tools = config["build-system"]["requires"]
    if len(tools) != 1 or not re.fullmatch("maturin==" + VERSION, tools[0]):
        raise ValueError("review the Python build environment")
    return {tools[0].replace("==", "@")}


def references(config: dict[str, Any]) -> Iterator[str]:
    for job in config["jobs"].values():
        for item in (job, *job.get("steps", [])):
            if "uses" in item:
                yield item["uses"]


def pins(text: str, workflow: dict[str, Any]) -> set[tuple[str, str, str]]:
    """Every parsed invocation needs a full commit and a release annotation."""
    found = PIN.findall(text)
    if sorted(references(workflow)) != sorted(
        f"{path}@{sha}" for path, sha, _ in found
    ):
        raise ValueError("unrecognized or unpinned action")
    result = set()
    for path, sha, tag in found:
        if any(s in (".", "..") for s in path.split("/")):
            raise ValueError("invalid action path")
        repo = "/".join(path.split("/")[:2])
        result.add((repo, sha, tag))
    return result


def actions(paths: Iterable[Path], fetch: Fetch) -> set[str]:
    yaml = import_module("yaml")
    found = set()
    for path in paths:
        text = path.read_text(encoding="utf-8")
        try:
            document = yaml.safe_load(text)
        except yaml.YAMLError as error:
            raise ValueError("invalid workflow syntax") from error
        found.update(pins(text, document))
    if not found:
        raise ValueError("no pinned actions")
    result = set()
    for repo, sha, tag in sorted(found):
        base = f"repos/{repo}/git"
        ref = fetch(f"{base}/ref/tags/{tag}")["object"]
        if ref["type"] == "tag" and re.fullmatch("[a-f0-9]{40}", ref["sha"]):
            ref = fetch(f"{base}/tags/{ref['sha']}")["object"]
        if ref["type"] != "commit" or ref["sha"] != sha:
            raise ValueError("action tag does not identify the pinned commit")
        result.add(f"{repo}@{tag[1:]}")
    return result


def alerts(ecosystem: str, inventory: set[str], fetch: Fetch) -> set[str]:
    """Bound the query length and request each page of active findings."""
    ids = set()
    versions = sorted(inventory)
    for i in range(0, len(versions), 25):
        for kind in ("reviewed", "malware"):
            for page in range(1, 11):
                query = urlencode(
                    dict(
                        ecosystem=ecosystem,
                        affects=",".join(versions[i : i + 25]),
                        type=kind,
                        is_withdrawn="false",
                        per_page=100,
                        page=page,
                    )
                )
                if len(query) > 2000:
                    raise ValueError("advisory request exceeds size limit")
                rows = fetch("advisories?" + query)
                if not isinstance(rows, list) or len(rows) > 100:
                    raise ValueError("invalid advisory response")
                for row in rows:
                    identifier = row["ghsa_id"]
                    if not re.fullmatch("GHSA(?:-[a-z0-9]{4}){3}", identifier):
                        raise ValueError("invalid advisory identifier")
                    ids.add(identifier)
                if len(rows) < 100:
                    break
            else:
                raise ValueError("too many results to verify inventory")
    return ids


def check(root: Path, fetch: Fetch) -> int:
    tools = root / ".github/workflows"
    inventories = {
        "rust": crates(root / "Cargo.lock"),
        "pip": build_tools(root / "pyproject.toml"),
        "actions": actions(
            (p for p in tools.iterdir() if p.suffix in {".yml", ".yaml"}), fetch
        ),
    }
    blocked = False
    for system, packages in inventories.items():
        findings = alerts(system, packages, fetch)
        print(
            f"{system} | {len(packages)} package versions | {len(findings)} advisories"
        )
        for identifier in sorted(findings):
            print("https://github.com/advisories/" + identifier)
        blocked |= bool(findings)
    return int(blocked)


def main() -> int:
    try:
        return check(ROOT, github)
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        IndexError,
        AttributeError,
        subprocess.SubprocessError,
        ImportError,
    ):
        print(
            "Advisory check incomplete. Check pins, inventory and API access.",
            file=sys.stderr,
        )
        return 2


if __name__ == "__main__":
    sys.exit(main())
