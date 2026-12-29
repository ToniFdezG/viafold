"""Replay local graphs across time zones and replace inputs during service."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from http.client import HTTPConnection
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
from collections.abc import Iterator

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_http import ROOT, check_admission, listening_port

FIXTURES = ROOT / "tests/fixtures"
DEMO = (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()
CLOCK = b'{"op":"clock","date":20260308,"times":[{"at_s":0},{"at_s":43200}]}'
REQUESTS = [b'{"op":"info"}', CLOCK, *DEMO, DEMO[0].replace(b"20260715", b"20260716")]
MIB = 1 << 20


def setup(command: Path, folder: Path) -> Path:
    definitions: list[dict[str, object]] = []
    for name, fixture in [
        ("scheduled", "fixture"),
        ("offset", "mixed_clock"),
        ("headways", "headways"),
    ]:
        data = folder / name
        data.mkdir()
        shutil.copyfile(FIXTURES / "grid.osm.pbf", data / "grid.osm.pbf")
        # All three graphs deliberately reuse the same feed key.
        shutil.copyfile(FIXTURES / f"{fixture}.zip", data / "shared.zip")
        graph = folder / f"private-{name}.viafold"
        subprocess.run([command, "build", data, graph], check=True, timeout=30)
        definitions.append(
            {
                "id": name,
                "file": graph.name,
                "resident_bytes": 12 * MIB,
                "load_bytes": 4 * MIB,
                "query_bytes": 8 * MIB,
            }
        )
    update = folder / "private.pb"
    shutil.copyfile(FIXTURES / "delayed.pb", update)
    definitions[0]["updates"] = [
        {"feed": "shared", "date": 20260715, "file": update.name}
    ]
    path = folder / "graphs.json"
    path.write_text(
        json.dumps({"memory_bytes": 128 * MIB, "graphs": definitions}), encoding="utf-8"
    )
    return path


@contextmanager
def serve(binary: Path, *args: str, queued: int = 0) -> Iterator[int]:
    with subprocess.Popen(
        [
            binary,
            "serve",
            *args,
            "--port",
            "0",
            "--workers",
            "4",
            "--routing-threads",
            "6",
            "--queue-timeout-ms",
            "5000",
            "--max-queued",
            str(max(32, queued + 8)),
            "--max-connections",
            str(max(128, queued + 16)),
            "--query-timeout-s",
            "30",
        ],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ) as child:
        try:
            yield listening_port(child)
        finally:
            child.terminate()
            try:
                stdout, stderr = child.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                child.kill()
                child.communicate()
                raise
        permitted = b"Graph refresh failed. Retained previous revisions."
        if stdout or any(line != permitted for line in stderr.splitlines()):
            raise RuntimeError("Unexpected server output")


def request(
    client: HTTPConnection,
    graph: str | None,
    body: bytes | None = None,
    *,
    path: str = "/v1/info",
    status: int = 200,
) -> bytes:
    headers = {} if graph is None else {"Viafold-Graph": graph}
    if body is not None:
        headers["Content-Type"] = "application/json"
        path = "/v1/query"
    client.request("GET" if body is None else "POST", path, body, headers)
    with client.getresponse() as reply:
        received = reply.read()
        if reply.status != status or reply.getheader("Cache-Control") != "no-store":
            raise ValueError(f"Unexpected reply status {reply.status} or cache policy")
        if b"private-" in received or b"private.pb" in received:
            raise ValueError("Disclosed an operator path")
        return received


def reference(command: Path, graph: Path, *updates: str) -> list[bytes]:
    with serve(command, str(graph), *updates) as port:
        with closing(HTTPConnection("127.0.0.1", port, timeout=20)) as client:
            answers = [request(client, None, q) for q in REQUESTS]
    data = subprocess.check_output(
        [command, "stream", graph, *updates],
        input=b"\n".join(REQUESTS) + b"\n",
        timeout=30,
    )
    if data != b"".join(answers):
        raise ValueError("The isolated server and CLI disagree")
    return answers


def wait_for(
    client: HTTPConnection, graph: str, index: int, before: bytes, after: bytes
) -> None:
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        value = request(client, graph, REQUESTS[index])
        if value == after:
            return
        if value != before:
            raise ValueError("A refresh exposed a partial revision")
        time.sleep(0.05)
    raise TimeoutError("Expected revision did not become available")


def check_group_capacity(
    command: Path,
    manifest: Path,
    expected: dict[str, list[bytes]],
    queued: int,
    bursts: int,
) -> None:
    """Saturate one ID while leaving two workers for the other graphs."""
    plan = json.loads(manifest.read_text(encoding="utf-8"))
    plan["graphs"][0]["admission"] = {"workers": 2, "max_queued": queued}
    limited = manifest.with_name("limited.json")
    limited.write_text(json.dumps(plan), encoding="utf-8")
    with serve(command, "--graphs", str(limited), queued=queued) as port:
        with closing(HTTPConnection("127.0.0.1", port, timeout=5)) as client:

            def probe(path: str, status: int) -> bytes:
                # The other IDs must still accept both routes and matrices.
                for name in ("headways", "offset"):
                    for i in (2, 3):
                        if request(client, name, REQUESTS[i]) != expected[name][i]:
                            raise ValueError("A saturated graph affected another ID")
                graph = "scheduled" if path == "/v1/info" else None
                return request(client, graph, path=path, status=status)

            check_admission(
                port,
                expected["scheduled"][0],
                probe,
                queued=queued,
                graph_id="scheduled",
                bursts=bursts,
            )


def exercise(command: Path, folder: Path, queued: int, bursts: int) -> None:
    manifest = setup(command, folder)
    scheduled = folder / "private-scheduled.viafold"
    offset = folder / "private-offset.viafold"
    headways = folder / "private-headways.viafold"
    update = folder / "private.pb"
    options = ["--updates", "shared", "20260715"]
    expected = {
        "scheduled": reference(command, scheduled, *options, str(update)),
        "offset": reference(command, offset),
        "headways": reference(command, headways),
    }
    check_group_capacity(command, manifest, expected, queued, bursts)
    cancelled = reference(command, scheduled, *options, str(FIXTURES / "cancel.pb"))
    assert json.loads(expected["scheduled"][1])["agency_timezone"] == "America/New_York"
    assert json.loads(expected["offset"][1])["agency_timezone"] == "Asia/Tokyo"
    assert expected["scheduled"][3] != cancelled[3]
    assert expected["offset"][2] != expected["offset"][-1]
    with serve(command, "--graphs", str(manifest), "--refresh-s", "1") as port:

        def replay(worker: int) -> None:
            names = list(expected)
            with closing(HTTPConnection("127.0.0.1", port, timeout=30)) as client:
                for i in range(3 * len(REQUESTS)):
                    name = names[(worker + i) % len(names)]
                    k = (i // len(names) + worker) % len(REQUESTS)
                    if request(client, name, REQUESTS[k]) != expected[name][k]:
                        raise ValueError("Wrong graph, calendar or snapshot")

        with closing(HTTPConnection("127.0.0.1", port, timeout=20)) as client:
            request(client, None, path="/readyz")
            request(client, None, status=400)
            request(client, "missing", status=404)
            request(client, "../not-an-id", DEMO[1], status=400)
            for name in expected:
                request(client, name, path="/readyz", status=503)
            with ThreadPoolExecutor(max_workers=16) as pool:
                list(pool.map(replay, range(32)))
            for name, answers in expected.items():
                request(client, name, path="/readyz")
                assert request(client, name) == answers[0]

            # Wait for the other file to publish before checking the broken one.
            replacement = folder / "next"
            replacement.write_bytes(b"invalid")
            replacement.replace(update)
            shutil.copyfile(headways, replacement)
            replacement.replace(offset)
            wait_for(
                client, "offset", 1, expected["offset"][1], expected["headways"][1]
            )
            assert request(client, "scheduled", DEMO[1]) == expected["scheduled"][3]
            shutil.copyfile(FIXTURES / "cancel.pb", replacement)
            replacement.replace(update)
            wait_for(client, "scheduled", 3, expected["scheduled"][3], cancelled[3])
            assert request(client, "scheduled", DEMO[0]) == cancelled[2]
            assert request(client, "headways", DEMO[0]) == expected["headways"][2]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument(
        "--queued", type=int, default=16, help="Waiting clients per burst (1..512)"
    )
    parser.add_argument(
        "--bursts", type=int, default=2, help="Bursts in one process (1..24)"
    )
    args = parser.parse_args()
    if not 1 <= args.queued <= 512 or not 1 <= args.bursts <= 24:
        parser.error("Use 1..512 queued clients and 1..24 bursts")
    with tempfile.TemporaryDirectory(prefix="viafold graphs ") as folder:
        exercise(
            args.binary.resolve(strict=True), Path(folder), args.queued, args.bursts
        )
    replaced = args.bursts * ((args.queued + 1) // 2)
    print(f"Reused {replaced} waiting places in {args.bursts} bursts of {args.queued}.")
    print("Independent clocks, concurrent replies and replacements agree.")


if __name__ == "__main__":
    main()
