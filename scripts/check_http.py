"""Exercise an installed Viafold binary over IPv4 loopback on a disposable port."""

import argparse
import http.client
import json
import os
import re
import selectors
import signal
import shutil
import socket
import subprocess
import tempfile
import time
from collections.abc import Callable
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

INVENTORY = b'{"op":"info"}'


def upload_headers(
    port: int, size: int = len(INVENTORY), *, graph_id: str | None = None
) -> bytes:
    selector = "" if graph_id is None else f"Viafold-Graph: {graph_id}\r\n"
    return (
        f"POST /v1/query HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n"
        f"{selector}Content-Type: application/json\r\nContent-Length: {size}\r\n"
        "Expect: 100-continue\r\n\r\n"
    ).encode()


def admitted(client: socket.socket) -> None:
    # Only an admitted upload can receive permission to send a body.
    with client.makefile("rb") as stream:
        if (
            not stream.readline(1024).startswith(b"HTTP/1.1 100 ")
            or stream.readline(1024) != b"\r\n"
        ):
            raise RuntimeError("Expected HTTP 100 admission")


def finish(client: socket.socket, inventory: bytes, *, sent: int = 0) -> None:
    client.sendall(INVENTORY[sent:])
    with http.client.HTTPResponse(client) as response:
        response.begin()
        if response.status != 200 or response.read() != inventory:
            raise RuntimeError("Replacement returned a different inventory")


def abandon_uploads(
    waiting: selectors.BaseSelector,
) -> tuple[int, socket.socket | None]:
    """Close alternating uploads together before either worker is released."""
    queued: list[socket.socket] = [key.data for key in waiting.get_map().values()]
    abandoned = queued[::2]
    for client in abandoned:
        waiting.unregister(client)
        client.shutdown(socket.SHUT_WR)
    # A reply proves that the server observed EOF. Waiting for replies
    # avoids guessing when the application received the notifications.
    for client in abandoned:
        client.settimeout(2)
        with http.client.HTTPResponse(client) as response:
            response.begin()
            assert response.status == 400
            assert response.getheader("Connection") == "close"
            assert json.loads(response.read()) == {
                "error": "upload closed before admission"
            }
        client.close()
    # An early byte must survive admission without blocking other clients.
    early = queued[1] if len(queued) > 1 else None
    if early is not None:
        early.sendall(INVENTORY[:1])
    return len(abandoned), early


def check_admission(
    port: int,
    inventory: bytes,
    probe: Callable[[str, int], bytes],
    queued: int,
    *,
    graph_id: str | None = None,
    bursts: int = 1,
) -> None:
    """Hold both workers and fill every waiting slot with incomplete uploads."""
    headers = upload_headers(port, graph_id=graph_id)
    # Reuse connections that delivered a complete response. Reopening
    # every socket for every burst can exhaust the driver's local ports.
    idle: list[socket.socket] = []
    opened: set[socket.socket] = set()

    def connect() -> socket.socket:
        if idle:
            return idle.pop()
        client = socket.create_connection(("127.0.0.1", port), timeout=5)
        opened.add(client)
        return client

    try:
        for _ in range(bursts):
            healthy = admission_burst(connect, headers, inventory, probe, queued)
            assert not idle and len(healthy) == queued + 1
            for client in opened.difference(healthy):
                client.close()
            opened.intersection_update(healthy)
            idle.extend(healthy)
            assert probe("/v1/info", 200) == inventory
    finally:
        for client in opened:
            client.close()


def admission_burst(
    connect: Callable[[], socket.socket],
    headers: bytes,
    inventory: bytes,
    probe: Callable[[str, int], bytes],
    queued: int,
) -> list[socket.socket]:
    """Return only the clients that drained an admitted response."""
    with selectors.DefaultSelector() as waiting:
        first, second = connect(), connect()
        for client in (first, second):
            client.sendall(headers)
            admitted(client)

        def enqueue() -> None:
            client = connect()
            waiting.register(client, selectors.EVENT_READ, client)
            client.sendall(headers)

        for _ in range(queued + 1):
            enqueue()

        def next_response() -> socket.socket:
            # Wake on an actual reply. Accept order can differ from connect order.
            [(key, _)] = waiting.select(timeout=4)
            waiting.unregister(key.fileobj)
            ready: socket.socket = key.data
            return ready

        with http.client.HTTPResponse(next_response()) as response:
            response.begin()
            assert response.status == 503
            assert response.getheader("Connection") == "close"
            assert json.loads(response.read()) == {"error": "all query slots busy"}
        assert json.loads(probe("/v1/info", 503)) == {"error": "all query slots busy"}
        assert json.loads(probe("/healthz", 200)) == {"status": "ok"}
        assert json.loads(probe("/readyz", 200)) == {"status": "ready"}

        early = None
        if queued:
            vacancies, early = abandon_uploads(waiting)
            for _ in range(vacancies):
                enqueue()
            assert json.loads(probe("/healthz", 200)) == {"status": "ok"}
        finish(first, inventory)
        healthy = [first]
        for _ in range(queued):
            extra = next_response()
            admitted(extra)
            finish(extra, inventory, sent=1 if extra is early else 0)
            healthy.append(extra)
        # The second client still occupies a slot.
        assert probe("/v1/info", 200) == inventory
        second.close()
        return healthy


def verify(binary: Path, graph: Path, port: int, updates: Path | None) -> None:
    def request(
        method: str, path: str, body: bytes = b"", status: int = 200, **headers: str
    ) -> bytes:
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
        try:
            connection.request(method, path, body=body, headers=headers)
            response = connection.getresponse()
            assert response.status == status, (path, response.status, status)
            assert response.getheader("Cache-Control") == "no-store"
            if status == 200:
                expected = (
                    "application/json" if method == "GET" else "application/x-ndjson"
                )
                assert response.getheader("Content-Type") == expected
            return response.read()
        finally:
            connection.close()

    def post(body: bytes, status: int = 200) -> bytes:
        return request(
            "POST", "/v1/query", body, status, **{"Content-Type": "application/json"}
        )

    health = request("GET", "/healthz")
    assert json.loads(health) == {"status": "ok"}
    inventory = request("GET", "/v1/info")
    check_admission(
        port,
        inventory,
        lambda path, status: request("GET", path, status=status),
        queued=3 if updates else 0,
    )
    assert json.loads(inventory)["linked_stops"] > 0
    assert json.loads(inventory)["dropped_trips"][0]["feed"] == "fixture"
    assert inventory == post(b'{"op":"info"}')
    clock = b'{"op":"clock","date":20260715,"times":[{"local":"2026-07-15T07:55:00"},{"at_s":30601},{"instant":"2026-07-15T12:30:01Z"},{"unix_s":1784118601}]}'
    conversions = json.loads(post(clock))
    assert conversions["type"] == "clock"
    assert [row["at_s"] for row in conversions["times"]] == [28500, 30601, 30601, 30601]
    assert conversions["times"][1]["local"] == "2026-07-15T08:30:01-04:00"
    nearby = b'{"op":"stops","near":{"point":[-77.05,38.9],"radius_m":0}}'
    locations = json.loads(post(nearby))
    assert locations["type"] == "stops" and locations["next"] is None
    assert [s["id"] for s in locations["stops"]] == ["A"]
    first = b'{"op":"routes","feed":"fixture","stop":"X","max_results":1}'
    lines = json.loads(post(first))
    assert lines["type"] == "routes" and lines["next"] == {
        "feed": "fixture",
        "id": "R1",
    }
    second = json.dumps({**json.loads(first), "after": lines["next"]}).encode()
    lines = json.loads(post(second))
    assert lines["next"] is None and lines["routes"][0]["id"] == "R2"
    access = b'{"op":"stop_access","point":[-77.05,38.9],"walk_minutes":5}'
    stops = json.loads(post(access))
    assert stops["type"] == "stop_access" and stops["status"] == "connected"
    assert stops["matched"] == 1 and not stops["truncated"]
    assert stops["snap"]["connector_ms"] == 0
    for timing in ("otp", "walk_speed", "per_step"):
        walk = json.dumps(
            {**json.loads(access), "pathway_timing": timing, "exact_entrances": True}
        ).encode()
        assert stops == json.loads(post(walk))
        station = json.dumps(
            {
                "op": "station_path",
                "feed": "fixture",
                "from": "A",
                "to": "B",
                "pathway_timing": timing,
            }
        ).encode()
        assert json.loads(post(station))["path"] is None
    board = b'{"op":"stop_board","date":20260715,"feed":"fixture","stop":"X","start_s":29400,"end_s":29701,"event":"arrival"}'
    arrivals = json.loads(post(board))
    assert arrivals["type"] == "stop_board" and arrivals["matched"] == 1
    assert arrivals["entries"][0]["time_s"] == 29400
    assert (stops["stops"][0]["id"], stops["stops"][0]["seconds"]) == ("A", 1)
    study = {
        "query": {
            "op": "matrix",
            "mode": "walk",
            "date": 20260715,
            "departures_s": [28500],
            "origins": [[-77.05, 38.9]],
            "destinations": [[-77.05, 38.9]],
        },
        "demand": [5],
    }
    studies: list[tuple[str, dict[str, object]]] = [
        (
            "facilities",
            {
                "model": {
                    "kind": "max_cover",
                    "cutoff_s": 900,
                    "count": 1,
                    "exact_node_limit": 5,
                }
            },
        ),
        ("catchment", {"cutoff_s": 900, "supply": [15]}),
    ]
    for op, opts in studies:
        body = json.dumps({"op": op, **study, **opts}).encode()
        result = json.loads(post(body))
        assert result["type"] == op and result["costs"]["resolution_s"] == 60
        assert result["sites"] == [0] if op == "facilities" else result["index"] == [3]
    request("GET", "/healthz", status=403, Host="example.org")
    request("GET", "/healthz", status=403, Origin="null")
    request("GET", "/readyz", status=403, Origin="null")
    request("GET", "/readyz", status=403, Host="example.org")
    request("GET", "/readyz?x=1", status=403)
    request("POST", "/v1/query", b"{}", 415)
    bad = post(b'{"op":"info","untrusted":1234}', 400)
    assert b"untrusted" not in bad and b"1234" not in bad
    post(b"x" * ((1 << 20) + 1), 413)
    post(b'{"op":"refresh"}', 400)
    window = b'{"op":"journey_window","query":{"origin":[-77.05,38.9],"destination":[-77.03,38.91],"date":20260715,"at_s":28737,"limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}},"through_s":28739,"step_s":1,"max_results":3}'
    if updates:

        def snapshot() -> dict[str, object]:
            [item] = json.loads(request("GET", "/v1/info"))["snapshots"]
            assert isinstance(item, dict)
            return item

        assert snapshot()["changed"] == 1
        assert len(json.loads(post(b'{"op":"alerts"}'))["alerts"]) == 1
        ready = updates.with_suffix(".ready")
        shutil.copyfile(ROOT / "tests/fixtures/cancel.pb", ready)
        ready.replace(updates)
        deadline = time.monotonic() + 12
        while not snapshot()["cancelled"]:
            if time.monotonic() > deadline:
                raise TimeoutError("Timed out waiting for a replacement snapshot")
            time.sleep(0.1)
        assert json.loads(request("GET", "/readyz")) == {"status": "ready"}
        route = (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()[1]
        assert json.loads(post(route))["candidate"] is None
        missing = json.loads(post(window))
        assert (
            missing["distinct"] == 0
            and missing["samples"] == [{"status": "unreachable"}] * 3
        )
        return
    examples = (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()
    scheduled = json.loads(examples[1])
    scheduled["policy"] = {"frequency_wait": "full_headway"}
    payload = json.dumps(scheduled).encode()
    assert post(payload) == post(examples[1])
    scheduled["policy"]["frequency_wait"] = "private-wait"
    bad = post(json.dumps(scheduled).encode(), 400)
    assert json.loads(bad)["error"] and b"private-wait" not in bad
    filtered = json.loads(examples[1])
    filtered["limits"]["route_filter"] = {
        "exclude": [{"feed": "fixture", "route": "R2"}]
    }
    denied = post(json.dumps(filtered).encode())
    assert json.loads(denied)["candidate"] is None
    filtered["limits"]["route_filter"]["exclude"][0]["route"] = "missing"
    bad = post(json.dumps(filtered).encode())
    assert json.loads(bad)["type"] == "error" and b"missing" not in bad
    clocks = json.loads(examples[0])
    del clocks["departures_s"]
    clocks.update(op="journey_matrix", at_s=[30600, 30601], arrive_by=True)
    service = b'{"op":"supply","date":20260715,"by":"pattern"}'
    fleet = b'{"op":"fleet","date":20260715,"include_runs":true,"grid":{"start_s":28800,"end_s":30601,"step_s":300}}'
    assign = json.dumps(
        {"op": "assign", **json.loads((ROOT / "examples/assignment.json").read_text())}
    ).encode()
    frequency = json.dumps(
        {
            "op": "assign_frequency",
            **json.loads((ROOT / "examples/frequency-assignment.json").read_text()),
        }
    ).encode()
    unsupported = json.dumps({**json.loads(frequency), "by_trip": True}).encode()
    assert json.loads(post(unsupported, 400))["error"]
    crowding = json.dumps({**json.loads(assign), "capacity": {"default": 16}}).encode()
    for line in [
        *examples,
        window,
        json.dumps(clocks).encode(),
        json.dumps({**clocks, "op": "journey_durations"}).encode(),
        service,
        fleet,
        assign,
        frequency,
        crowding,
    ]:
        fixed = subprocess.check_output(
            [binary, "stream", graph], input=line + b"\n", timeout=15
        )
        assert fixed == post(line)
        if line == window:
            assert json.loads(fixed)["choices"][0]["at_s"] == 28738
        if line == frequency:
            frames = [json.loads(row) for row in fixed.splitlines()]
            assert frames[0]["journey"]["waiting_s"] == 1800
            assert frames[-2]["estimated"] == 12
            assert frames[-1] == {"type": "end", "rows": 9}
        if line == crowding:
            assert json.loads(fixed.splitlines()[-2])["crowding"]["over_capacity"] == 1
    bad_rule = {"kind": "trip", "feed": "fixture", "trip": "private-id", "capacity": 18}
    invalid = json.dumps(
        {**json.loads(assign), "capacity": {"rules": [bad_rule]}}
    ).encode()
    bad = post(invalid)
    assert json.loads(bad)["type"] == "error" and b"private-id" not in bad
    export = json.dumps(
        {
            "op": "export",
            "file": "table.parquet",
            "query": json.loads(
                (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()[0]
            ),
        }
    ).encode()
    assert b"table.parquet" not in post(export, 400)
    many = json.dumps({"op": "snap", "points": [[-77.05, 38.9]] * 4096}).encode()
    assert len(json.loads(post(many))["projections"]) == 4096
    assert request("GET", "/healthz") == health
    assert json.loads(request("GET", "/readyz")) == {"status": "ready"}


def check_socket_limit(port: int) -> None:
    """A complete request must wait until an idle connection gives up its place."""
    addr = ("127.0.0.1", port)
    # This first request proves the single connection was accepted. Its
    # keep-alive socket then holds an incomplete second header.
    conn = http.client.HTTPConnection(*addr, timeout=5)
    try:
        conn.request("GET", "/healthz")
        with conn.getresponse() as response:
            assert response.status == 200
            assert json.loads(response.read()) == {"status": "ok"}
        assert conn.sock is not None
        first = conn.sock
        first.sendall(b"GET /healthz HTTP/1.1\r\n")
        with socket.create_connection(addr, timeout=5) as second:
            second.sendall(
                f"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n".encode()
            )
            with selectors.DefaultSelector() as selector:
                selector.register(second, selectors.EVENT_READ)
                if selector.select(timeout=0.1):
                    raise AssertionError(
                        "A second client bypassed the connection limit"
                    )
            assert not first.recv(1)
            with http.client.HTTPResponse(second) as response:
                response.begin()
                assert response.status == 200
                assert json.loads(response.read()) == {"status": "ok"}
    finally:
        conn.close()
    # Cancelling an accepted incomplete header releases the same place.
    with socket.create_connection(addr, timeout=5) as abandoned:
        abandoned.sendall(b"GET /healthz HTTP/1.1\r\n")
    fresh = http.client.HTTPConnection(*addr, timeout=5)
    try:
        fresh.request("GET", "/healthz")
        with fresh.getresponse() as response:
            assert response.status == 200
            assert json.loads(response.read()) == {"status": "ok"}
    finally:
        fresh.close()


def check_shutdown(child: subprocess.Popen[bytes], port: int, signum: int) -> None:
    """Finish an admitted upload after closing an idle keep-alive connection."""
    host = ("127.0.0.1", port)
    with (
        socket.create_connection(host, timeout=5) as idle,
        socket.create_connection(host, timeout=5) as active,
    ):
        idle.sendall(
            f"GET /v1/info HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n".encode()
        )
        with http.client.HTTPResponse(idle) as response:
            response.begin()
            assert response.status == 200 and not response.will_close
            inventory = response.read()
        active.sendall(upload_headers(port))
        admitted(active)
        child.send_signal(signum)
        # EOF synchronizes with the listener closing, without a sleep.
        assert idle.recv(1) == b""
        assert child.poll() is None
        try:
            extra = socket.create_connection(host, timeout=2)
        except ConnectionRefusedError:
            pass
        else:
            extra.close()
            raise AssertionError("listener still accepts new clients while draining")
        finish(active, inventory)
        assert active.recv(1) == b""
    assert child.wait(timeout=5) == 0


def check_shutdown_timeout(child: subprocess.Popen[bytes], port: int) -> None:
    """An incomplete body outlives the one-second shutdown budget."""
    with socket.create_connection(("127.0.0.1", port), timeout=5) as client:
        client.sendall(upload_headers(port))
        admitted(client)
        child.send_signal(signal.SIGTERM)
        assert child.wait(timeout=5) == 1
        assert client.recv(1) == b""


def listening_port(child: subprocess.Popen[bytes]) -> int:
    assert child.stderr is not None
    with selectors.DefaultSelector() as selector:
        selector.register(child.stderr, selectors.EVENT_READ)
        if not selector.select(timeout=15):
            raise TimeoutError("Server startup timed out")
    address = re.fullmatch(
        rb"Listening on http://127\.0\.0\.1:(\d+)\n", child.stderr.readline()
    )
    if not address:
        raise RuntimeError("Server did not start on IPv4 loopback")
    return int(address[1])


def exercise(
    binary: Path, graph: Path, updates: Path | None = None, *, limited: bool = False
) -> None:
    flags = (
        [
            "--updates",
            "fixture",
            "20260715",
            str(updates),
            "--refresh-s",
            "1",
            "--queue-timeout-ms",
            "5000",
            "--max-queued",
            "3",
        ]
        if updates
        else []
    )
    if limited:
        flags.extend(["--max-connections", "1", "--connection-timeout-s", "1"])
    with subprocess.Popen(
        [
            binary,
            "serve",
            graph,
            "--port",
            "0",
            "--workers",
            "2",
            "--routing-threads",
            "2",
            "--query-timeout-s",
            "60",
            "--shutdown-timeout-s",
            "1" if limited else "10",
            *flags,
        ],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ) as child:
        try:
            port = listening_port(child)
            if limited:
                check_socket_limit(port)
                if os.name == "posix":
                    check_shutdown_timeout(child, port)
            else:
                verify(binary, graph, port, updates)
                if os.name == "posix":
                    check_shutdown(
                        child,
                        port,
                        signal.SIGINT if updates else signal.SIGTERM,
                    )
        finally:
            child.terminate()
            try:
                stdout, stderr = child.communicate(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.communicate()
                raise
        expected = (
            b"HTTP shutdown deadline reached\n"
            if limited and os.name == "posix"
            else b""
        )
        if stdout or stderr != expected:
            raise RuntimeError("Server emitted unexpected output during requests")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        for name in ("grid.osm.pbf", "fixture.zip"):
            shutil.copyfile(ROOT / "tests/fixtures" / name, folder / name)
        graph = folder / "test.viafold"
        binary = args.binary.resolve(strict=True)
        subprocess.run([binary, "build", folder, graph], check=True, timeout=15)
        exercise(binary, graph)
        source = folder / "test.pb"
        shutil.copyfile(ROOT / "tests/fixtures/delayed.pb", source)
        exercise(binary, graph, source)
        exercise(binary, graph, limited=True)
    print("Loopback service and CLI responses agree.")


if __name__ == "__main__":
    main()
