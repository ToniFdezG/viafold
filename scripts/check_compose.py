"""Test the private Compose example in a disposable project on a local Docker host."""

import argparse
from contextlib import contextmanager
from collections.abc import Iterator
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_cli
from check_container import BUNDLE, docker

ROOT = Path(__file__).resolve().parents[1]
CONFIG = ROOT / "docker"
URL = "https://viafold:8443"
CLOCK = b'{"op":"clock","date":20260715,"times":[{"at_s":28800}]}'
EARLY = "2026-07-15T12:00:00Z"
LATE = "2026-07-14T23:00:00Z"


class Project:
    def __init__(self, work: Path, image: str):
        self.work = work
        self.name = "viafold-check-" + secrets.token_hex(8)
        self.example = work / "example"
        self.config = self.example / "docker"
        container = (
            docker(
                "create", "--pull=never", "--network=none", "--read-only", "--", image
            )
            .decode()
            .strip()
        )
        try:
            docker("cp", f"{container}:{BUNDLE}/example", str(self.example))
        finally:
            docker("rm", container)
        self.files = [str(self.config / "compose.yaml")]
        self.env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("VIAFOLD_", "COMPOSE_"))
        }
        directory = subprocess.check_output(
            ["sh", self.config / "demo-certs"],
            env={**self.env, "TMPDIR": str(work)},
            stderr=subprocess.PIPE,
            text=True,
            timeout=30,
        ).strip()
        assert (
            Path(directory).parent == work and not (Path(directory) / "ca.key").exists()
        )
        self.env.update(
            VIAFOLD_IMAGE=image,
            VIAFOLD_INPUT=str(self.example / "input"),
            VIAFOLD_PROBE=str(ROOT / "scripts/check_compose_client.py"),
            VIAFOLD_TLS_DIR=directory,
            VIAFOLD_TLS_USER=f"{os.getuid()}:{os.getgid()}",
        )
        self.env_file = work / "empty.env"
        self.env_file.touch()

    def compose(
        self, *args: str, data: bytes = b"", test_client: bool = False
    ) -> bytes:
        files = [*self.files]
        if test_client:
            files.append(str(CONFIG / "compose.check.yaml"))
        command = [
            "docker",
            "compose",
            "--project-name",
            self.name,
            "--env-file",
            str(self.env_file),
        ]
        for file in files:
            command.extend(["--file", file])
        return subprocess.check_output(
            [*command, *args], env=self.env, cwd=self.work, input=data, timeout=180
        )

    def build(self, source: str, graph: str, status: str) -> None:
        self.env["VIAFOLD_INPUT"] = str(self.work / source)
        report = self.compose(
            "run", "--rm", "-T", "builder", "build", "/input", graph, "--reuse"
        )
        assert json.loads(report) == {"status": status}

    def probe(self, matrix: bytes, *options: str) -> None:
        self.compose(
            "run",
            "--rm",
            "--no-deps",
            "-T",
            "client",
            *options,
            test_client=True,
            data=matrix,
        )

    def client(self, *args: str, body: bytes = b"") -> bytes:
        return self.compose(
            "run", "--rm", "--no-deps", "-T", "client", *args, data=body
        )

    def query(self, body: bytes, *headers: str) -> bytes:
        return self.client(
            *headers,
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            URL + "/v1/query",
            body=body,
        )

    def status(self, path: str, *headers: str) -> int:
        return int(
            self.client(
                *headers,
                "--no-fail",
                "-o",
                "/dev/null",
                "-w",
                "%{response_code}",
                URL + path,
            )
        )

    def clock(self, graph: str) -> str:
        record = json.loads(self.query(CLOCK, "-H", "Viafold-Graph: " + graph))
        (value,) = record["times"]
        assert record["type"] == "clock" and value["at_s"] == 28800
        return str(value["utc"])

    def settings(self) -> None:
        engine, gateway = (
            self.compose("ps", "-q", service).decode().strip()
            for service in ("viafold", "gateway")
        )
        server, proxy = json.loads(
            subprocess.check_output(["docker", "inspect", engine, gateway], timeout=15)
        )
        for record in (server, proxy):
            limits = record["HostConfig"]
            assert limits["ReadonlyRootfs"] and not limits["PortBindings"]
            assert limits["CapDrop"] == ["ALL"]
            assert limits["NanoCpus"] == 10**9 and limits["PidsLimit"] == 64
            assert limits["Memory"] == limits["MemorySwap"] == 256 * 2**20
        assert server["Config"]["User"] == "65532:65532"
        assert proxy["Config"]["User"] == self.env["VIAFOLD_TLS_USER"]
        assert proxy["HostConfig"]["NetworkMode"] == "container:" + engine
        assert all(not m["RW"] for m in server["Mounts"])
        assert "/graph" in {m["Destination"] for m in server["Mounts"]}
        command = server["Config"]["Cmd"]
        limited = str(CONFIG / "compose.limited.yaml") in self.files
        assert command[command.index("--max-connections") + 1] == (
            "1" if limited else "16"
        )
        assert command[command.index("--workers") + 1] == "2"
        if not limited:
            assert command[command.index("--tcp-nodelay") + 1] == self.env.get(
                "VIAFOLD_TCP_NODELAY", "off"
            )
        (network,) = server["NetworkSettings"]["Networks"]
        (info,) = json.loads(
            subprocess.check_output(
                ["docker", "network", "inspect", network], timeout=15
            )
        )
        assert info["Internal"]

    @contextmanager
    def serving(self) -> Iterator[None]:
        self.compose("up", "-d", "--wait", "--wait-timeout", "60")
        self.settings()
        yield
        self.compose("stop")
        codes = self.compose("ps", "--all", "--format", "{{.Service}} {{.ExitCode}}")
        assert sorted(codes.splitlines()) == [b"gateway 0", b"viafold 0"]
        logs = self.compose("logs", "--no-color", "viafold", "gateway")
        for sensitive in (
            b"private-probe",
            b"-77.05",
            b"shared.zip",
            b"/graph/",
            b"client.key",
        ):
            assert sensitive not in logs
        self.compose("down")


def check_one(project: Project) -> None:
    for status in ("created", "reused"):
        report = project.compose("run", "--rm", "-T", "builder")
        assert json.loads(report) == {"status": status}
    batch = (project.example / "transfer.ndjson").read_bytes()
    reference = project.compose(
        "run",
        "--rm",
        "-T",
        "--no-deps",
        "viafold",
        "stream",
        "demo.viafold",
        data=batch,
    )
    check_cli.verify_results(reference)
    for index in range(2):
        if index:
            project.env["VIAFOLD_TCP_NODELAY"] = "on"
        with project.serving():
            assert json.loads(project.client()) == {"status": "ready"}
            assert (
                b"".join(project.query(request) for request in batch.splitlines())
                == reference
            )
            if index == 0:
                project.probe(batch.splitlines()[0])
    del project.env["VIAFOLD_TCP_NODELAY"]
    project.files.append(str(CONFIG / "compose.limited.yaml"))
    with project.serving():
        project.probe(batch.splitlines()[0], "single-connection")
    project.files.pop()
    print(
        "Verified all records across restart, access controls, connection and worker recovery."
    )


def check_graphs(project: Project) -> None:
    for name, archive in (("first", "weekday.zip"), ("second", "mixed_clock.zip")):
        source = project.work / name
        source.mkdir(mode=0o755)
        for filename, target in (
            ("input/grid.osm.pbf", "grid.osm.pbf"),
            (f"clocks/{archive}", "shared.zip"),
        ):
            shutil.copyfile(project.example / filename, source / target)
            (source / target).chmod(0o644)
        source.chmod(0o755)
        project.build(name, name + ".viafold", "created")

    project.files.append(str(project.config / "compose.graphs.yaml"))
    with project.serving():
        assert project.status("/v1/info") == 400
        assert project.status("/readyz", "-H", "Viafold-Graph: missing") == 404
        assert project.status("/readyz", "-H", "Viafold-Graph: early") == 503
        assert project.clock("early") == EARLY and project.clock("late") == LATE
        assert project.status("/readyz", "-H", "Viafold-Graph: early") == 200
        project.build("second", "first.viafold", "rebuilt")
        deadline = time.monotonic() + 25
        while (instant := project.clock("early")) != LATE:
            assert instant == EARLY and time.monotonic() < deadline
            time.sleep(0.5)
        assert project.clock("late") == LATE
        project.build("first", "first.viafold", "rebuilt")

    # The smaller allowance fits a cold query but cannot retain both graphs
    # during the next load. Readiness observes eviction without warming the ID.
    spec = json.loads((project.config / "graphs.json").read_bytes())
    spec["memory_bytes"] = 32 * 2**20
    manifest = project.work / "limited.json"
    manifest.write_text(json.dumps(spec), encoding="utf-8")
    manifest.chmod(0o644)
    project.env["VIAFOLD_MANIFEST"] = str(manifest)
    project.env["VIAFOLD_TCP_NODELAY"] = "on"
    with project.serving():
        for current, other, expected in (
            ("early", "late", EARLY),
            ("late", "early", LATE),
            ("early", "late", EARLY),
        ):
            assert project.clock(current) == expected
            assert project.status("/readyz", "-H", "Viafold-Graph: " + current) == 200
            assert project.status("/readyz", "-H", "Viafold-Graph: " + other) == 503
    print("Verified separate clocks, replacement, eviction, reload and clean shutdown.")


def check(image: str) -> None:
    if not __debug__:
        raise RuntimeError("Run the Compose checks with Python assertions enabled")
    with tempfile.TemporaryDirectory(prefix="viafold-compose-") as work:
        project = Project(Path(work).resolve(), image)
        try:
            check_one(project)
            check_graphs(project)
        finally:
            # Only the random project created for this invocation owns this volume.
            project.compose("down", "--volumes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("image", help="Trusted local Viafold image")
    check(parser.parse_args().image)
