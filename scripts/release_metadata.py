"""Derive the public installation text and project URLs from a guarded preview."""

from dataclasses import dataclass, field
from email.parser import BytesHeaderParser
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[1]
REPO = "https://github.com/ToniFdezG/viafold"
GUARD = "Private :: Do Not Upload"


def version() -> str:
    with (ROOT / "Cargo.toml").open("rb") as stream:
        value = tomllib.load(stream)["package"]["version"]
    if not isinstance(value, str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", value):
        raise ValueError("Check the stable release version")
    return value


@dataclass(frozen=True)
class Release:
    """An explicit target for a clean, reviewed build. Ordinary builds omit it."""

    revision: str
    version: str = field(default_factory=version, init=False)

    def __post_init__(self) -> None:
        if not re.fullmatch(r"[a-f0-9]{40}", self.revision):
            raise ValueError("Supply the full distribution commit")

    @property
    def install(self) -> str:
        return f'uv add "viafold=={self.version}"\n'

    def pin(self, text: str) -> str:
        """Pin the repository guides and raw diagrams to this release."""
        return re.sub(
            r"(https://(?:github\.com/ToniFdezG/viafold/(?:blob|tree)|"
            r"raw\.githubusercontent\.com/ToniFdezG/viafold)/)"
            r"(?:[a-f0-9]{40}|main)/",
            lambda m: f"{m[1]}{self.revision}/",
            text,
        )

    def page(self, preview: str) -> str:
        intro, start, rest = preview.partition(
            "The preview is distributed as a local file."
        )
        _, end, examples = rest.partition("The wheel includes the Python API")
        if not start or not end or intro.count("## Install the preview") != 1:
            raise ValueError("Review the project page installation section")
        intro = intro.replace("## Install the preview", "## Install Viafold")
        install = f"""
Open your [uv](https://docs.astral.sh/uv/) project. In a new
folder, run `uv init --bare` first. Install the matching wheel
from PyPI with

```sh
{self.install}```

To keep an installed Python 3.13 interpreter, add `--python 3.13`
to both commands.

"""
        return self.pin(intro + install + end + examples)

    def convert(self, raw: bytes) -> bytes:
        """Replace only the guard, reviewed links and install instructions."""
        text = raw.decode("utf-8").replace("\r\n", "\n")
        header, _, body = text.partition("\n\n")
        headers = BytesHeaderParser().parsebytes(raw)
        classifiers(headers.get_all("Classifier", []), None)
        line = f"Classifier: {GUARD}\n"
        preview = (ROOT / "python/PYPI.md").read_text(encoding="utf-8")
        if (
            headers.get_all("Name") != ["viafold"]
            or headers.get_all("Version") != [self.version]
            or body.rstrip("\n") + "\n" != preview
            or (header + "\n").splitlines(keepends=True).count(line) != 1
        ):
            raise ValueError("Unexpected preview metadata or description")
        public = "".join(
            row for row in (header + "\n").splitlines(keepends=True) if row != line
        )
        return (self.pin(public) + "\n" + self.page(preview)).encode()


def classifiers(source: list[str], release: Release | None) -> list[str]:
    """The source must always contain exactly the reviewed PyPI upload guard."""
    if [v for v in source if v.startswith("Private ::")] != [GUARD]:
        raise ValueError("Missing or unexpected preview guard")
    return [v for v in source if release is None or v != GUARD]
