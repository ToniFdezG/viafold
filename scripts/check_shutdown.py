"""Stop a busy loopback server and verify each admitted or queued matrix."""

import argparse
import http.client
import selectors
import signal
import socket
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path

from check_http import admitted, listening_port, upload_headers

ROOT = Path(__file__).resolve().parents[1]
PARTIAL = b"GET /readyz HTTP/1.1\r\n"


def response(client: socket.socket, status: int) -> bytes:
    with http.client.HTTPResponse(client) as reply:
        reply.begin()
        assert reply.status == status
        return reply.read()


def burst(
    child: subprocess.Popen[bytes], body: bytes, expected: bytes, signum: int
) -> None:
    port = listening_port(child)
    fields = f" HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n".encode()
    upload = upload_headers(port, len(body))

    with ExitStack() as stack:

        def start(head: bytes) -> socket.socket:
            conn = stack.enter_context(
                socket.create_connection(("127.0.0.1", port), timeout=6)
            )
            conn.sendall(head)
            return conn

        idle = []
        for i in range(32):
            client = start(b"GET /healthz" + fields)
            assert response(client, 200) == b'{"status":"ok"}'
            if i % 2:
                client.sendall(PARTIAL)
            idle.append(client)
        partial = [start(PARTIAL) for _ in range(8)]
        active = [start(upload) for _ in range(8)]
        for client in active:
            admitted(client)

        # Keep every worker waiting for a body. The first refusal proves
        # that the server saw the other eight headers before the signal.
        extra = [start(upload) for _ in range(9)]
        with selectors.DefaultSelector() as waiting:
            for client in extra:
                waiting.register(client, selectors.EVENT_READ, client)
            [(key, _)] = waiting.select(timeout=4)
            refused: socket.socket = key.data
            extra.remove(refused)
        assert response(refused, 503) == b'{"error":"all query slots busy"}'
        ready = start(b"GET /readyz" + fields)
        assert response(ready, 200) == b'{"status":"ready"}'

        child.send_signal(signum)
        for client in [ready, *idle, *partial]:
            assert client.recv(1) == b""
        assert child.poll() is None
        for client in active:
            client.sendall(body)
        for client in extra:
            admitted(client)
            client.sendall(body)
        for client in [*active, *extra]:
            assert response(client, 200) == expected
            assert client.recv(1) == b""
        assert child.wait(timeout=7) == 0


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument(
        "graph", type=Path, help="Graph from the synthetic transfer example"
    )
    parser.add_argument("--rounds", type=int, default=2)
    args = parser.parse_args()
    if sys.platform not in {"darwin", "linux"} or not 1 <= args.rounds <= 256:
        parser.error("Use 1 to 256 rounds on Linux or macOS")
    binary = args.binary.resolve(strict=True)
    body = (ROOT / "examples/transfer.ndjson").read_bytes().splitlines()[0]
    expected = subprocess.check_output(
        [binary, "stream", args.graph], input=body + b"\n", timeout=15
    )
    assert expected.splitlines()[-1] == b'{"type":"end","rows":2}'
    command = [
        binary,
        "serve",
        args.graph,
        "--port",
        "0",
        "--workers",
        "8",
        "--routing-threads",
        "8",
        "--queue-timeout-ms",
        "10000",
        "--shutdown-timeout-s",
        "5",
        "--max-connections",
        "64",
    ]
    for i in range(args.rounds):
        with subprocess.Popen(
            command,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        ) as child:
            try:
                burst(child, body, expected, signal.SIGINT if i % 2 else signal.SIGTERM)
            finally:
                if child.poll() is None:
                    child.kill()
                out, err = child.communicate(timeout=6)
        assert not out and not err
    print(f"Checked {args.rounds} shutdowns and {args.rounds * 16} matrix streams.")


if __name__ == "__main__":
    main()
