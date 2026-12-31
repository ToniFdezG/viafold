"""Peak memory of a native command launched by a larger Python process."""

from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
import os
from pathlib import Path
import resource
import signal
import subprocess
import sys
import tempfile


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
