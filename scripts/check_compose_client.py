"""Exercise the private gateway from an isolated Compose client with test keys."""

from concurrent.futures import ThreadPoolExecutor, wait
from contextlib import ExitStack, closing
from http.client import HTTPSConnection
import json
from pathlib import Path
import socket
import ssl
import sys
import time

KEYS = Path("/run/secrets")
QUERY = "/v1/query"
JSON = {"Content-Type": "application/json"}


def credentials(*, identify: bool) -> ssl.SSLContext:
    context = ssl.create_default_context(cafile=KEYS / "ca.crt")
    if identify:
        context.load_cert_chain(KEYS / "client.crt", KEYS / "client.key")
    return context


def connect(context: ssl.SSLContext) -> HTTPSConnection:
    return HTTPSConnection("viafold", 8443, context=context, timeout=5)


def request(
    context: ssl.SSLContext,
    path: str,
    *,
    headers: dict[str, str] | None = None,
    body: bytes | None = None,
) -> tuple[int, bytes]:
    with closing(connect(context)) as client:
        client.request("GET" if body is None else "POST", path, body, headers or {})
        with client.getresponse() as reply:
            return reply.status, reply.read()


def boundary(context: ssl.SSLContext) -> None:
    assert not (KEYS / "server.key").exists()
    try:
        with socket.create_connection(("viafold", 8787), timeout=3):
            raise AssertionError("Another container could reach the loopback API")
    except ConnectionRefusedError:
        pass
    assert request(credentials(identify=False), "/healthz")[0] == 400
    assert request(context, "/healthz", headers={"Host": "invalid:8443"})[0] == 403
    assert (
        request(context, "/healthz", headers={"Origin": "https://invalid.test"})[0]
        == 403
    )
    assert request(context, "/healthz?private-probe")[0] == 403
    assert request(context, "/readyz", headers={"Viafold-Graph": "unused"})[0] == 400
    assert (
        request(context, QUERY, headers={**JSON, "Expect": "100-continue"}, body=b"{}")[
            0
        ]
        == 417
    )
    # The gateway must reject the declared size without reading an upload.
    with closing(connect(context)) as client:
        client.putrequest("POST", QUERY)
        client.putheader("Content-Length", str(1_048_576 + 1))
        client.endheaders()
        with client.getresponse() as reply:
            assert reply.status == 413


def start_upload(conn: HTTPSConnection, body: bytes) -> None:
    conn.putrequest("POST", QUERY)
    conn.putheader("Content-Type", "application/json")
    conn.putheader("Content-Length", str(len(body)))
    conn.endheaders(body[:-1])


def single_connection(context: ssl.SSLContext, body: bytes) -> None:
    """A second worker is idle, but the only upstream connection is occupied."""
    with (
        ThreadPoolExecutor(max_workers=1) as pool,
        closing(connect(context)) as active,
        closing(connect(context)) as probe,
    ):
        status, expected = request(context, QUERY, headers=JSON, body=body)
        assert status == 200
        start_upload(active, body)
        probe.request("GET", "/healthz")
        result = pool.submit(probe.getresponse)
        assert not wait([result], timeout=0.15).done
        active.send(body[-1:])
        with active.getresponse() as response:
            assert response.status == 200 and response.read() == expected
        with result.result(timeout=5) as reply:
            assert reply.status == 200 and json.loads(reply.read()) == {"status": "ok"}


def admission(context: ssl.SSLContext, body: bytes) -> None:
    """Hold both workers at an incomplete upload, then release them together."""

    def matrix() -> bytes:
        status, result = request(context, QUERY, headers=JSON, body=body)
        assert status == 200
        return result

    reference = matrix()
    with ExitStack() as stack:
        uploads = [stack.enter_context(closing(connect(context))) for _ in range(2)]
        for conn in uploads:
            start_upload(conn, body)

        # An inventory call may reach the router before the second upload.
        # Wait for the specified refusal instead of assuming a scheduling delay.
        deadline = time.monotonic() + 4
        while True:
            status, reply = request(context, "/v1/info")
            if status == 503:
                assert json.loads(reply) == {"error": "all query slots busy"}
                break
            assert status == 200 and time.monotonic() < deadline
        assert request(context, "/healthz") == (200, b'{"status":"ok"}')
        assert request(context, "/readyz") == (200, b'{"status":"ready"}')
        for conn in uploads:
            conn.send(body[-1:])
        for conn in uploads:
            with conn.getresponse() as response:
                assert response.status == 200 and response.read() == reference

    with ThreadPoolExecutor(max_workers=2) as pool:
        results = [pool.submit(matrix) for _ in range(12)]
        assert all(result.result() == reference for result in results)


if __name__ == "__main__":
    client_context = credentials(identify=True)
    payload = sys.stdin.buffer.read()
    if sys.argv[1:] == ["single-connection"]:
        single_connection(client_context, payload)
    else:
        boundary(client_context)
        admission(client_context, payload)
