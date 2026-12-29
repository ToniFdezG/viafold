"""An offline example backed by the same files as the transfer tutorial."""

from collections.abc import Iterator
from contextlib import contextmanager
from importlib.resources import files
from pathlib import Path
from tempfile import TemporaryDirectory

from ._client import Network, PathLike, build


@contextmanager
def example_network(*, binary: PathLike | None = None) -> Iterator[Network]:
    """Build and open the bundled synthetic network in a private directory.

    Use service date 20260715. Each context builds once and owns a single
    synchronous reader. Finish each query before the next. On exit close
    the reader and remove all temporary files, including on failure.
    Accepts the same optional executable override as build and Network.
    """
    data = files("viafold").joinpath("_example_data")
    with TemporaryDirectory(prefix="viafold-example-") as folder:
        root = Path(folder)
        for name in ("grid.osm.pbf", "fixture.zip"):
            (root / name).write_bytes(data.joinpath(name).read_bytes())
        graph = root / "example.viafold"
        build(root, graph, binary=binary)
        with Network(graph, binary=binary) as network:
            yield network
