"""Peak memory of a native command launched by a larger Python process."""

from collections.abc import Iterator, Sequence
from contextlib import contextmanager
from dataclasses import dataclass, field
import os
from pathlib import Path
import re
import resource
import selectors
import signal
import subprocess
import sys
import tempfile
from threading import Timer
import time
from typing import IO


@dataclass(frozen=True)
class Meter:
    report: Path | None

    @property
    def prefix(self) -> tuple[str, ...]:
        """Run GNU time as a small parent. Only that parent's child supplies RSS."""
        if self.report is None:
            return ()
        return ("/usr/bin/time", "-q", "-o", str(self.report), "-f", "%M", "--")

    def peak_bytes(self, usage: resource.struct_rusage) -> int:
        if self.report is None:
            return usage.ru_maxrss
        value = self.report.read_bytes().strip()
        if not value.isdigit() or int(value) == 0:
            raise RuntimeError("Missing or invalid GNU time peak RSS")
        return int(value) * 1024


@contextmanager
def meter() -> Iterator[Meter]:
    """Collect peak RSS through exit, including cleanup. Never reuse a result file."""
    if sys.platform == "darwin":
        yield Meter(None)
        return
    if sys.platform != "linux" or not os.access("/usr/bin/time", os.X_OK):
        raise RuntimeError("Use macOS or install GNU time at /usr/bin/time on Linux")
    # Linux can retain the launcher's high-water mark across exec. A direct
    # wait4 from Python can give tiny commands the peak of the entire driver.
    with tempfile.TemporaryDirectory() as work:
        yield Meter(Path(work) / "peak")


def stop_group(process: subprocess.Popen[bytes], *, force: bool = False) -> None:
    """Stop only a command started in its own session, including its monitor."""
    # GNU time ignores SIGINT while waiting, so it can still flush its report.
    try:
        # On macOS there is only one process. Signalling an empty group can
        # report EPERM while that child is waiting to be reaped.
        send = os.killpg if sys.platform == "linux" else os.kill
        send(process.pid, signal.SIGKILL if force else signal.SIGINT)
    except ProcessLookupError:
        pass  # The caller still reaps an already exited process.


@dataclass(frozen=True)
class Cost:
    """Lifetime costs of one command, collected after all of its output."""

    usage: resource.struct_rusage
    elapsed_s: float
    peak_bytes: int

    @property
    def cpu_s(self) -> float:
        return self.usage.ru_utime + self.usage.ru_stime


@dataclass
class Trial:
    """Read child streams inside the context and cost only after success."""

    child: subprocess.Popen[bytes]
    started: float
    cost: Cost = field(init=False, repr=False)


def _reap(child: subprocess.Popen[bytes], server: bool) -> resource.struct_rusage:
    """Only this command contributes to the sample, even after earlier trials."""
    if server:
        if child.poll() is not None:
            raise RuntimeError("Server exited before shutdown")
        stop_group(child)
    deadline = time.monotonic() + 5
    while True:
        pid, status, usage = os.wait4(child.pid, os.WNOHANG if server else 0)
        if pid:
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode and not (server and child.returncode == -signal.SIGINT):
                raise RuntimeError(f"Measured command failed (exit {child.returncode})")
            return usage
        if time.monotonic() >= deadline:
            raise TimeoutError("Server shutdown timed out")
        time.sleep(0.002)


@contextmanager
def command(
    args: Sequence[str | Path],
    *,
    stdin: int | IO[bytes] = subprocess.DEVNULL,
    stdout: int | IO[bytes] = subprocess.DEVNULL,
    stderr: int | IO[bytes] | None = subprocess.DEVNULL,
    server: bool = False,
    timeout: float | None = None,
) -> Iterator[Trial]:
    """Own the whole process group. Never publish costs for an aborted run."""
    with meter() as monitor:
        start = time.perf_counter()
        with subprocess.Popen(
            [*monitor.prefix, *args],
            stdin=stdin,
            stdout=stdout,
            stderr=stderr,
            start_new_session=True,
        ) as child:
            trial = Trial(child, start)
            timer = None
            try:
                if timeout is not None:
                    # A truncated frame can leave both sides waiting for input.
                    timer = Timer(
                        timeout, stop_group, args=(child,), kwargs={"force": True}
                    )
                    timer.start()
                yield trial
                if child.stdin is not None:
                    child.stdin.close()
                usage = _reap(child, server)
                trial.cost = Cost(
                    usage, time.perf_counter() - start, monitor.peak_bytes(usage)
                )
            finally:
                if timer is not None and timer.is_alive():
                    timer.cancel()
                    timer.join()
                if child.poll() is None:
                    stop_group(child, force=True)


def run(
    args: Sequence[str | Path],
    *,
    stdout: IO[bytes],
    stdin: int | IO[bytes] = subprocess.DEVNULL,
    stderr: int | IO[bytes] | None = subprocess.DEVNULL,
) -> Cost:
    """Measure a noninteractive command with output redirected to a file."""
    with command(args, stdin=stdin, stdout=stdout, stderr=stderr) as trial:
        pass
    return trial.cost


def _port(child: subprocess.Popen[bytes], timeout: float) -> int:
    """Enforce the startup deadline even if the child emits a partial line."""
    assert child.stderr is not None
    line = bytearray()
    deadline = time.monotonic() + timeout
    with selectors.DefaultSelector() as selector:
        selector.register(child.stderr, selectors.EVENT_READ)
        while len(line) < 128 and b"\n" not in line:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not selector.select(remaining):
                raise TimeoutError("Server startup timed out")
            chunk = os.read(child.stderr.fileno(), 128 - len(line))
            if not chunk:
                break
            line.extend(chunk)
    address = re.match(rb"Listening on http://127\.0\.0\.1:(\d{1,5})\n", line)
    if not address or not 1 <= int(address[1]) <= 65535:
        raise RuntimeError("Server failed to start on loopback")
    return int(address[1])


@contextmanager
def server(
    binary: Path,
    graph: Path,
    flags: Sequence[str],
    timeout: float,
) -> Iterator[tuple[Trial, int, float]]:
    """Yield a trial, loopback port and time from launch to listening in seconds."""
    with command(
        [binary, "serve", graph, "--port", "0", *flags],
        stderr=subprocess.PIPE,
        server=True,
    ) as trial:
        port = _port(trial.child, timeout)
        yield trial, port, time.perf_counter() - trial.started
