"""Repeatable process overhead measurements with a scripted model.

Live measurements require a container template. The default scripted mode uses
a fresh temporary directory and a new process for every sample, never a login.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import statistics
import subprocess
import resource
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

from .manifest import RIVAL_PINS


def _summary(values: list[float | None]) -> dict[str, float | None]:
    values = [value for value in values if value is not None]
    if not values:
        return {"median": None, "min": None, "max": None, "spread": None}
    return {"median": statistics.median(values), "min": min(values), "max": max(values), "spread": max(values) - min(values)}


def _rss(pid: int) -> float:
    status = Path(f"/proc/{pid}/status")
    if status.exists():
        for line in status.read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("VmRSS:"):
                return float(line.split()[1]) / 1024
    try:
        sample = subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)], text=True).strip()
        return float(sample) / 1024 if sample else 0.0
    except (OSError, ValueError, subprocess.CalledProcessError):
        return 0.0


def _command(arm: str, scripted: bool, calls: int, *, idle: bool = False) -> list[str]:
    if scripted:
        return [sys.executable, "-m", "bench.speed_worker", "--arm", arm, "--calls", str(calls), "--idle" if idle else "--stream"]
    raise RuntimeError("live speed runs require a fresh-container command for each arm")


def measure_process(arm: str, *, scripted: bool, calls: int) -> dict[str, Any]:
    with tempfile.TemporaryDirectory(prefix="blink-bench-speed-") as workdir:
        env = os.environ.copy()
        env.update({"HOME": workdir, "BLINKCODE_HOME": workdir, "NO_COLOR": "1", "BENCHMARK_SCRIPTED_MODEL": "1", "PYTHONPATH": str(Path(__file__).resolve().parent.parent)})
        version_start = time.perf_counter_ns()
        version = subprocess.run(_command(arm, scripted, 0), cwd=workdir, env=env, capture_output=True, text=True, check=False)
        version_ms = (time.perf_counter_ns() - version_start) / 1_000_000
        started = time.perf_counter_ns()
        cpu_before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime + resource.getrusage(resource.RUSAGE_CHILDREN).ru_stime
        process = subprocess.Popen(_command(arm, scripted, calls), cwd=workdir, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)
        first_frame_ms = None
        memory_after_start = 0.0
        memory_after_calls = 0.0
        stream_started = time.perf_counter()
        frames = 0
        if process.stdout is not None:
            for line in process.stdout:
                if first_frame_ms is None:
                    first_frame_ms = (time.perf_counter_ns() - started) / 1_000_000
                    memory_after_start = _rss(process.pid)
                frames += 1
                memory_after_calls = _rss(process.pid)
        process.wait(timeout=60)
        stream_seconds = max(0.001, time.perf_counter() - stream_started)
        memory_after_calls = memory_after_calls or _rss(process.pid)
        # CPU percentage is an approximate process-time ratio over streaming wall time.
        usage_after = resource.getrusage(resource.RUSAGE_CHILDREN)
        cpu_after = usage_after.ru_utime + usage_after.ru_stime
        cpu_ms = max(0.0, (cpu_after - cpu_before) * 1000)
        idle_start = time.perf_counter()
        idle_before = resource.getrusage(resource.RUSAGE_CHILDREN)
        idle = subprocess.run(_command(arm, scripted, 0, idle=True), cwd=workdir, env=env, capture_output=True, text=True, check=False, timeout=60)
        idle_ms = (time.perf_counter() - idle_start) * 1000
        idle_after = resource.getrusage(resource.RUSAGE_CHILDREN)
        idle_cpu = max(0.0, ((idle_after.ru_utime + idle_after.ru_stime) - (idle_before.ru_utime + idle_before.ru_stime)) / max(0.001, idle_ms / 1000) * 100)
        return {"version": version.stdout.strip(), "version_ms": version_ms, "first_frame_ms": first_frame_ms or 0.0,
                "memory_after_start_mb": memory_after_start, "memory_after_calls_mb": memory_after_calls,
                "cpu_stream_percent": cpu_ms / 1000 / stream_seconds * 100 if cpu_ms else 0.0,
                "idle_cpu_percent": idle_cpu if idle.returncode == 0 else 0.0, "frames": frames,
                "download_bytes": _download_size(arm)}


def _download_size(arm: str) -> int | None:
    path = os.environ.get(f"BENCHMARK_{arm.upper().replace('-', '_')}_BINARY")
    if path and Path(path).is_file():
        return Path(path).stat().st_size
    return None


def run(config: dict[str, Any], *, scripted: bool) -> dict[str, Any]:
    if not scripted and not config.get("container_command"):
        raise ValueError("live speed requires container_command and a fresh container per sample")
    repeats = int(config.get("repeats", 3))
    calls = int(config.get("tool_calls", 24))
    results: dict[str, Any] = {"scripted_model": scripted, "repeats": repeats, "tool_calls": calls, "arms": {}, "limits": {
        "start_to_first_frame_ms": 50, "version_ms": 10, "idle_cpu_percent": 0.1, "download_bytes": 20 * 1024 * 1024}}
    for arm in config.get("arms", list(RIVAL_PINS)):
        samples = [measure_process(arm, scripted=scripted, calls=calls) for _ in range(repeats)]
        fields = {key: _summary([float(sample[key]) if sample[key] is not None else None for sample in samples]) for key in ("version_ms", "first_frame_ms", "memory_after_start_mb", "memory_after_calls_mb", "cpu_stream_percent", "idle_cpu_percent", "download_bytes")}
        fields["version"] = samples[0]["version"]
        fields["frames"] = samples[0]["frames"]
        results["arms"][arm] = fields
    return results


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", required=True)
    parser.add_argument("--scripted", action="store_true")
    parser.add_argument("--out")
    args = parser.parse_args()
    config = json.loads(Path(args.config).read_text(encoding="utf-8"))
    result = run(config, scripted=args.scripted)
    payload = json.dumps(result, indent=2, sort_keys=True)
    if args.out:
        Path(args.out).write_text(payload + "\n", encoding="utf-8")
    print(payload)
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
