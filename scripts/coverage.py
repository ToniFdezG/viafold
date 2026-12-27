"""Measure lines and functions in the shipped Rust sources with the pinned LLVM."""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "coverage"
SCOPES = {"library": "src/", "adapters": "src/bin/", "kernel": "crates/kernel/src/"}
# Initial, deliberately conservative gates. See CONTRIBUTING.md.
FLOORS = {"library": 90.0, "adapters": 75.0, "kernel": 70.0}


def tool_dir() -> Path:
    def rustc(*args: str) -> str:
        return subprocess.check_output(["rustc", *args], text=True).strip()

    host = next(
        line[6:] for line in rustc("-vV").splitlines() if line.startswith("host: ")
    )
    tools = Path(rustc("--print", "sysroot")) / "lib" / "rustlib" / host / "bin"
    if not (tools / "llvm-cov").is_file():
        raise SystemExit(
            "Install coverage tools with rustup component add llvm-tools-preview"
        )
    return tools


def run_tests(raw: Path) -> list[Path]:
    """Collect just the instrumented binaries of this run, including the CLI."""
    env = dict(os.environ)
    env.update(
        CARGO_TARGET_DIR=str(OUT),
        RUSTFLAGS="-Cinstrument-coverage",
        LLVM_PROFILE_FILE=str(raw / "%p-%m.profraw"),
        CARGO_INCREMENTAL="0",
    )
    command = [
        "cargo",
        "test",
        "--workspace",
        "--locked",
        "--lib",
        "--bins",
        "--tests",
        "--message-format=json",
    ]
    outputs = {OUT / "debug" / "viafold"}
    with subprocess.Popen(
        command, stdout=subprocess.PIPE, text=True, env=env
    ) as process:
        assert process.stdout is not None
        for line in process.stdout:
            if not line.startswith("{"):
                print(line, end="")
                continue
            artifact = json.loads(line)
            if artifact.get("reason") == "compiler-message":
                print(artifact["message"]["rendered"], file=sys.stderr)
            if (
                artifact.get("reason") == "compiler-artifact"
                and artifact.get("executable")
                and artifact["profile"]["test"]
            ):
                outputs.add(Path(artifact["executable"]))
    if process.returncode:
        raise SystemExit(process.returncode)
    return sorted(outputs)


def scope(path: str) -> str | None:
    for key in ("adapters", "library", "kernel"):
        if path.startswith(SCOPES[key]):
            return key
    return None


def report(tools: Path, raw: Path, bins: list[Path], html: bool) -> None:
    inputs = sorted(raw.glob("*.profraw"))
    if not inputs:
        raise SystemExit("No instrumented tests produced coverage")
    profile = raw / "run.profdata"
    subprocess.run(
        [tools / "llvm-profdata", "merge", "-sparse", "-o", profile, *inputs],
        check=True,
    )
    options = [
        f"-instr-profile={profile}",
        "-ignore-filename-regex=(/tests/|/.cargo/|/rustc/)",
        *(arg for item in bins for arg in ("-object", str(item))),
    ]
    result = subprocess.check_output(
        [tools / "llvm-cov", "export", "-summary-only", *options]
    )
    files = {}
    for entry in json.loads(result)["data"][0]["files"]:
        path = Path(entry["filename"]).resolve()
        if path.is_relative_to(ROOT):
            rel = path.relative_to(ROOT).as_posix()
            if scope(rel):
                files[rel] = entry["summary"]
    if html:
        subprocess.run(
            [
                tools / "llvm-cov",
                "show",
                "-format=html",
                f"-output-dir={OUT / 'html'}",
                *options,
            ],
            check=True,
        )
    metrics = {}
    failed = []
    for key, floor in FLOORS.items():
        subset = [v for file, v in files.items() if scope(file) == key]
        metrics[key] = {}
        for unit in ["lines", "functions", "regions"]:
            count = sum(item[unit]["count"] for item in subset)
            covered = sum(item[unit]["covered"] for item in subset)
            if not count:
                raise SystemExit(f"No {unit} measured for {key}")
            rate = 100 * covered / count
            metrics[key][unit] = {
                "covered": covered,
                "count": count,
                "percent": round(rate, 3),
            }
            print(f"{key:10s} {unit:10s} {covered:6d} / {count:6d}   {rate:6.2f}%")
            if unit == "lines" and rate < floor:
                failed.append(f"{key} below {floor}% line coverage")
    summary = {"metrics": metrics, "files": dict(sorted(files.items()))}
    (OUT / "summary.json").write_text(
        json.dumps(summary, indent=2) + "\n", encoding="utf-8"
    )
    if destination := os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(destination).open("a", encoding="utf-8") as out:
            print("### Native test coverage\n", file=out)
            print("| Component | Lines | Minimum | Functions | Regions |", file=out)
            print("| --- | ---: | ---: | ---: | ---: |", file=out)
            for name, result in metrics.items():
                print(
                    f"| {name} | {result['lines']['percent']:.2f}% | {FLOORS[name]:.0f}% "
                    f"| {result['functions']['percent']:.2f}% | {result['regions']['percent']:.2f}% |",
                    file=out,
                )
    if failed:
        raise SystemExit("\n".join(failed))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--html", action="store_true", help="Render local annotated sources"
    )
    args = parser.parse_args()
    os.chdir(ROOT)
    tools = tool_dir()
    OUT.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=OUT) as folder:
        raw = Path(folder)
        report(tools, raw, run_tests(raw), args.html)


if __name__ == "__main__":
    main()
