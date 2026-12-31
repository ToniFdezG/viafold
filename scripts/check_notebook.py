"""Run a trusted notebook in a new local Jupyter kernel and discard outputs."""

from importlib import import_module
from pathlib import Path
import sys
import tempfile

EXPECTED = """\
Both files match.
Minutes to Alpha, Transfer, Bravo
07:55 [0, 15, 35]
08:00 [0, None, None]
R1 08:00:00 to 08:10:00
R2 08:15:00 to 08:30:00
Arrival after walking 08:30:01
Trip with 301 seconds required None
"""

# Check the plotted values and coordinates as well as the text equivalent.
MAP_CHECK = """
from matplotlib.collections import PathCollection
expected_points = [(-77.05, 38.9), (-77.04, 38.905), (-77.03, 38.91)]
assert len(fig.axes) == 2
for panel, when, values in zip(fig.axes, ["07:55", "08:00"],
                               [("15 min", "35 min"), ("no trip", "no trip")], strict=True):
    assert panel.get_title() == f"From Alpha at {when}"
    points = [tuple(p) for c in panel.collections if isinstance(c, PathCollection)
              for p in c.get_offsets()]
    assert points == expected_points
    assert [t.get_text() for t in panel.texts] == [
        "Alpha · 0 min", f"Transfer · {values[0]}", f"Bravo · {values[1]}"
    ]
"""


def check(path: Path) -> None:
    nbformat = import_module("nbformat")
    source = nbformat.read(path, as_version=4)
    nbformat.validate(source)
    if any(
        c.get("outputs") or c.get("execution_count") is not None for c in source.cells
    ):
        raise ValueError("Clear saved results and execution counts before sharing")
    source.cells.append(nbformat.v4.new_code_cell(MAP_CHECK))
    config = import_module("traitlets.config").Config()
    config.KernelManager.transport = "ipc"
    with tempfile.TemporaryDirectory() as work:
        # The kernel starts in a different directory from the notebook client.
        config.KernelManager.ip = str(Path(work).resolve() / "ipc")
        client = import_module("nbclient").NotebookClient(
            source, kernel_name="python3", config=config, timeout=60, startup_timeout=20
        )
        client.execute(cwd=work)
    outputs = [o for c in source.cells for o in c.get("outputs", [])]
    stdout = "".join(o.text for o in outputs if o.get("name") == "stdout")
    kernel = f"Python {sys.version.split()[0]} in {sys.executable}\nViafold 0.1.0\n"
    if stdout != kernel + EXPECTED:
        raise RuntimeError("Unexpected kernel, package, matrix or itinerary")
    if sum("image/png" in o.get("data", {}) for o in outputs) != 1:
        raise RuntimeError("Expected the two departures on a single map")
    print("Verified the active kernel, input digests, matrix, map and missed transfer.")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
