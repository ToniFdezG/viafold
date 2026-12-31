"""Exercise an installed Python client against a different, trusted command."""

import argparse
import hashlib
import json
from pathlib import Path
import tempfile


def checksum(file: Path) -> str:
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(graph: Path, inputs: Path, executable: Path, expected: str) -> None:
    """Check stream and HTTP responses, recovery and an unchanged graph."""
    import viafold

    if checksum(executable) != expected or executable.samefile(viafold.executable()):
        raise RuntimeError("The test requires a different verified engine")
    before = checksum(graph)
    sample = [json.loads(line) for line in inputs.read_bytes().splitlines()]
    if [q["op"] for q in sample] != ["matrix", "route", "route"]:
        raise RuntimeError("Unexpected compatibility workload")
    reference = None
    with tempfile.TemporaryDirectory() as work:
        missing = Path(work) / "missing.viafold"
        for reader in (viafold.Network, viafold.serve):
            for binary in (viafold.executable(), executable):
                try:
                    with reader(missing, binary=binary):
                        raise RuntimeError("Opened a missing graph")
                except viafold.ViafoldError:
                    pass
                with reader(graph, binary=binary) as client:
                    try:
                        list(client.records({"op": "info", "unknown": True}))
                    except viafold.QueryError:
                        pass
                    else:
                        raise RuntimeError("Unknown field accepted")
                    results = [list(client.records(q)) for q in sample]
                    rows, departure, arrival = results
                    if (
                        [r["minutes"] for r in rows] != [[15, 35], [None, None]]
                        or len(departure) != 1
                        or len(arrival) != 1
                        or departure[0]["candidate"]["arrival_s"] != 30601
                        or arrival[0]["candidate"]["departure_s"] != 28738
                        or departure[0]["candidate"]["estimated"] is not False
                        or arrival[0]["candidate"]["estimated"] is not False
                    ):
                        raise RuntimeError("Invalid transfer result")
                    if reference is not None and reference != results:
                        raise RuntimeError(
                            "Responses differ across versions or transports"
                        )
                    reference = results
                if before != checksum(graph):
                    raise RuntimeError("Reading the saved graph changed its contents")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("graph", type=Path)
    parser.add_argument("sample", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("digest")
    args = parser.parse_args()
    check(args.graph, args.sample, args.binary, args.digest)
    print("Both commands agree on the saved graph with this client.")
