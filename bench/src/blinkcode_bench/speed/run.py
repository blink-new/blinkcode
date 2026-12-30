"""Measures real releases of coding agents, each run in a fresh container without a login.

python -m blinkcode_bench.speed.run --repeats 5 --out results/speed.json
"""

from __future__ import annotations

import argparse
import asyncio
import itertools
import json
import math
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import tomllib
import urllib.request
from collections.abc import Sequence
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field, replace
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from .. import tokens, wire
from ..model_server import ModelServer
from ..script import Scene, streamed_words
from .screen import Replay, shows

ROOT = Path(__file__).resolve().parents[3]
HARNESSES = ROOT / "harnesses"
PROBE = Path(__file__).with_name("probe.py")
MODEL = "deepseek/deepseek-v4.1-flash-1214"
NETWORK = "blinkcode-speed"
CALLS = 24
STREAM_SECONDS = 10
SCENES = (
    Scene(
        when="read all notes",
        commands=tuple(f"cat notes/part-{number:02d}.txt" for number in range(1, CALLS + 1)),
        say="NOTES-READ",
    ),
    Scene(when="say hello", say="HELLO"),
    Scene(when="tell me everything", stream_words=(STREAM_SECONDS + 3) * 1000, say="STREAM-OVER"),
)


NOTES, HELLO, STREAM = SCENES
#: What is typed in each kind of run, and where. The project has 24 files and a commit; the other is empty.
PROMPTS = {"version": NOTES.when, "session": NOTES.when, "stream": STREAM.when, "empty": HELLO.when}
PROJECT, EMPTY = "/work", "/empty"


@dataclass(frozen=True)
class Program:
    key: str
    label: str
    argv: list[str]
    version: str = ""
    args: list[str] = field(default_factory=list)
    env: dict[str, str] = field(default_factory=dict)
    files: dict[str, str] = field(default_factory=dict)
    packages: list[str] = field(default_factory=list)
    note: str = ""
    from_source: bool = False

    @property
    def image(self) -> str:
        return f"blinkcode-speed/{self.key}"


def programs() -> dict[str, Program]:
    listed = tomllib.loads((HARNESSES / "programs.toml").read_text())
    return {key: Program(key=key, **entry) for key, entry in listed.items()}


def source_version() -> str:
    return tomllib.loads((ROOT.parent / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def docker(*arguments: str, check: bool = True) -> str:
    done = subprocess.run(["docker", *arguments], capture_output=True, text=True, check=False)
    if check and done.returncode:
        raise RuntimeError(f"docker {arguments[0]} failed: {done.stderr.strip()[-2000:]}")
    return done.stdout.strip()


def _compile() -> None:
    """Blink Code has no release yet, so its release build is made from this checkout."""
    target = "x86_64-unknown-linux-musl"
    subprocess.run(["rustup", "target", "add", target], cwd=ROOT.parent, check=True)
    command = ["cargo", "build", "--release", "--locked", "--bin", "blinkcode", "--target", target]
    subprocess.run(command, cwd=ROOT.parent, check=True)
    shutil.copy(ROOT.parent / "target" / target / "release" / "blinkcode", HARNESSES / "blinkcode")


def build(program: Program) -> None:
    if program.from_source:
        _compile()
    docker("build", "-q", "--build-arg", f"PROGRAM={program.key}", "-t", program.image, str(HARNESSES))


def gateway() -> str:
    """The address of this machine on a network that leads nowhere else."""
    if subprocess.run(["docker", "network", "inspect", NETWORK], capture_output=True, check=False).returncode:
        docker("network", "create", "--internal", NETWORK)
    return docker("network", "inspect", "-f", "{{(index .IPAM.Config 0).Gateway}}", NETWORK)


async def _container(program: Program, job: dict[str, Any], files: dict[str, str]) -> dict[str, Any]:
    """One measurement in one new container. Returns what the probe wrote, and the raw screen."""
    folder = Path(tempfile.mkdtemp(prefix="blinkcode-speed-"))
    try:
        (folder / "probe.py").write_text(PROBE.read_text())
        (folder / "job.json").write_text(json.dumps(job))
        for name, text in files.items():
            target = folder / "home" / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)
        (folder / "home").mkdir(exist_ok=True)
        # The home folder is copied, so the program owns it and can't reach the probe's files.
        start = (
            "cp -r /bench/home/. /home/agent/ && chown -R agent:agent /home/agent && chmod 700 /bench"
            " && exec python3 /bench/probe.py /bench"
        )
        process = await asyncio.create_subprocess_exec(
            "docker", "run", "--rm", "--network", NETWORK, "--memory", "8g", "--pids-limit", "1024",
            # For the probe, which reads the memory maps of another user's processes. The program has none.
            "--cap-add", "SYS_PTRACE", "--security-opt", "no-new-privileges",
            "-v", f"{folder}:/bench", program.image, "sh", "-c", start,
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT,
        )  # fmt: skip
        output, _ = await asyncio.wait_for(process.communicate(), timeout=job["work_limit"] + 180)
        written = folder / "result.json"
        if not written.exists():
            return {"failed": f"the probe wrote no result: {output.decode(errors='replace')[-1500:]}"}
        result = json.loads(written.read_text())
        if (folder / "screen.bin").exists():
            result["screen"] = Replay((folder / "screen.bin").read_bytes(), result.pop("output"))
        return result
    finally:
        shutil.rmtree(folder, ignore_errors=True)


class Bench:
    def __init__(self, server: ModelServer, url: str, idle: float = 15, version_runs: int = 5):
        self.server = server
        self.url = url
        self.idle = idle
        self.version_runs = version_runs

    def _fill(self, text: str, folder: str = PROJECT) -> str:
        return text.replace("{url}", self.url).replace("{model}", MODEL).replace("{folder}", folder)

    async def measure(self, program: Program, kind: str) -> dict[str, Any]:
        self.server.forget()
        folder = EMPTY if kind == "empty" else PROJECT
        argv = [*program.argv, *(["--version"] if kind == "version" else program.args)]
        home = {"HOME": "/home/agent", "USER": "agent", "SHELL": "/bin/bash", "LANG": "C.UTF-8"}
        terminal = {
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "PATH": "/usr/local/bin:/usr/bin:/bin",
        }
        job = {
            "kind": "ask" if kind == "empty" else kind,
            "argv": [self._fill(word) for word in argv],
            "env": {**home, **terminal, **{key: self._fill(value) for key, value in program.env.items()}},
            "cwd": folder,
            "uid": 4242,
            "server": self.url,
            "prompt": PROMPTS[kind],
            "start_limit": 30,
            "settle": 5,
            "idle": self.idle,
            "work_limit": 180,
            "stream_window": STREAM_SECONDS,
            "version_runs": self.version_runs,
        }
        files = {name: self._fill(text, folder) for name, text in program.files.items()}
        result = await _container(program, job, files)
        result["requests"] = self.server.records
        return result


def _failed(*reasons: str) -> dict[str, Any]:
    return {"problem": "; ".join(reasons)}


def read_version(result: dict[str, Any], program: Program) -> dict[str, Any]:
    if program.version.split(",")[0] not in result["version_text"]:
        return _failed(f"expected version {program.version}, got {result['version_text']!r}")
    return {"version_ms": statistics.median(result["version_ms"])}


def _scene_requests(result: dict[str, Any]) -> list[dict[str, Any]]:
    return [record for record in result["requests"] if record.get("scene")]


def _asked(record: dict[str, Any]) -> wire.Request:
    return wire.read(record["format"], record["body"])


def _typed_letters_left(result: dict[str, Any]) -> bool:
    """The letters that tested the prompt must be gone before the real words are typed."""
    screen = result["screen"].screen_at(result["asked_at"])
    return "ZZ" in screen or re.search(r"(^|\s)Z(\s|$)", screen) is not None


def read_session(result: dict[str, Any], _: Program) -> dict[str, Any]:
    """Turns one session into numbers. What was measured before the work counts even if the work failed."""
    if _typed_letters_left(result):
        return _failed("the letters typed during start were still in the prompt")
    turns = _scene_requests(result)
    first = _asked(turns[0])
    return {
        "first_output_ms": result["first_output_ms"],
        "prompt_takes_key_ms": result["prompt_takes_key_ms"],
        "memory_after_start_mb": result["memory_after_start"]["pss_mb"],
        "idle_cpu_percent": result["idle_cpu_percent"],
        "idle_bytes_per_minute": result["idle_bytes"] / result["idle_seconds"] * 60,
        "tokens_before_first_word": tokens.count_request(first) - tokens.count(NOTES.when),
        "processes": [part["name"] for part in result["memory_after_start"]["processes"]],
        "rss_after_start_mb": result["memory_after_start"]["rss_mb"],
        "side_requests": len([r for r in result["requests"] if r.get("format") and not r.get("scene")]),
        **_read_work(result, turns),
    }


def _read_work(result: dict[str, Any], turns: list[dict[str, Any]]) -> dict[str, Any]:
    """The numbers of the 24 commands, after checking that each ran and gave its output back."""
    results = [item.text for item in _asked(turns[-1]).items if item.kind == "tool_result"]
    ran = [f"note {number:02d} line 80" in text for number, text in enumerate(results, 1)]
    if len(ran) != CALLS or not all(ran):
        said = f'. It said: "{results[-1][:200]}"' if results else ""
        return _failed(f"{sum(ran)} of {CALLS} commands gave their output back to the model{said}")
    if result["screen"].until(shows(NOTES.say), result["asked_at"]) is None:
        return _failed("the last answer never showed on the screen")
    steps = [(after["at"] - before["answered_at"]) * 1000 for before, after in itertools.pairwise(turns)]
    return {
        "memory_after_calls_mb": result["memory_after_calls"]["pss_mb"],
        "rss_after_calls_mb": result["memory_after_calls"]["rss_mb"],
        "step_ms": statistics.median(steps),
    }


def _shown_after(result: dict[str, Any], sent_from: float) -> list[float]:
    """For each heading of the stream, the milliseconds from when it was sent until it was on the screen."""
    scene = STREAM
    pieces = streamed_words(scene.stream_words)
    sent = {
        int(pieces[place + 1]): sent_from * 1e9 + place / scene.words_per_second * 1e9
        for place, piece in enumerate(pieces[:-1])
        if piece == " Step"
    }
    seen = result["screen"].first_seen(re.compile(r"Step (\d+)\b"))
    return [
        (seen[str(number)] - at) / 1e6 if str(number) in seen else math.inf for number, at in sent.items()
    ]


def read_stream(result: dict[str, Any], _: Program) -> dict[str, Any]:
    turn = result["last_turn"]
    rate = STREAM.stream_words / (turn["answered_at"] - turn["streaming"])
    shown = _shown_after(result, turn["streaming"])
    problems = []
    if _typed_letters_left(result):
        problems.append("the letters typed during start were still in the prompt")
    if not 0.97 < rate / STREAM.words_per_second < 1.03:
        problems.append(f"the server sent {rate:.0f} tokens a second")
    if result["window_ended_at"] / 1e9 > turn["answered_at"]:
        problems.append("the stream ended before the measurement did")
    if missed := shown.count(math.inf):
        problems.append(f"{missed} of the {len(shown)} headings of the answer never showed on the screen")
    if problems:
        return _failed(*problems)
    return {
        "stream_cpu_percent": result["stream_cpu_percent"],
        "stream_kb_per_second": result["stream_bytes"] / result["stream_seconds"] / 1024,
        "shown_after_ms": statistics.median(shown),
    }


def read_empty(result: dict[str, Any], _: Program) -> dict[str, Any]:
    """The first question, typed as soon as the prompt takes a key. Work put off until then shows here."""
    record = _scene_requests(result)[0]
    return {
        "tokens_in_an_empty_folder": tokens.count_request(_asked(record)) - tokens.count(HELLO.when),
        "first_request_after_ms": record["at"] * 1000 - result["entered_at"] / 1e6,
        "enters": result["enters"],
    }


READERS = {"version": read_version, "empty": read_empty, "session": read_session, "stream": read_stream}


def read(kind: str, result: dict[str, Any], program: Program) -> dict[str, Any]:
    """The numbers of one run, or the reason why there are none, with the program's own last words."""
    if "failed" in result:
        words = " ".join(result["screen"].screen_at().split())[-200:] if "screen" in result else ""
        return _failed(result["failed"] + (f'. It said: "{words}"' if words else ""))
    return READERS[kind](result, program)


def summary(samples: Sequence[dict[str, Any]]) -> dict[str, dict[str, float]]:
    """Median, lowest and highest of every number, over the runs that gave one."""
    values: dict[str, list[float]] = {}
    for sample in samples:
        for name, value in sample.items():
            if name != "repeat" and isinstance(value, (int, float)):
                values.setdefault(name, []).append(value)
    return {
        name: {"median": statistics.median(found), "low": min(found), "high": max(found), "runs": len(found)}
        for name, found in values.items()
    }


def download_bytes(program: Program) -> int:
    """What a person fetches to install it on 64-bit Linux: the size of each package file as published."""
    lock = json.loads((HARNESSES / program.key / "package-lock.json").read_text())["packages"]
    wanted = program.packages
    if wanted == ["*"]:
        test = 'while read -r one; do [ -d "/opt/agent/$one" ] && echo "$one"; done; true'
        keys = "\n".join(key for key in lock if key)
        done = subprocess.run(
            ["docker", "run", "--rm", "-i", "--network", "none", program.image, "sh", "-c", test],
            input=keys, capture_output=True, text=True, check=True,
        )  # fmt: skip
        wanted = done.stdout.split()
    with ThreadPoolExecutor(8) as pool:
        return sum(pool.map(_published_size, (lock[key]["resolved"] for key in wanted)))


def _published_size(url: str) -> int:
    with urllib.request.urlopen(urllib.request.Request(url, method="HEAD"), timeout=30) as reply:
        if length := reply.headers["content-length"]:
            return int(length)
    # Some servers don't say, so the file is fetched and counted.
    with urllib.request.urlopen(url, timeout=120) as reply:
        return sum(map(len, iter(lambda: reply.read(1 << 20), b"")))


def machine() -> dict[str, Any]:
    info = Path("/proc/cpuinfo").read_text()
    memory = int(re.search(r"MemTotal:\s+(\d+)", Path("/proc/meminfo").read_text())[1])  # type: ignore[index]
    model = re.search(r"model name\s*:\s*(.+)", info)
    virtual = subprocess.run(["systemd-detect-virt"], capture_output=True, text=True, check=False)
    return {
        "cpu": model[1] if model else platform.machine(),
        "cores": os.cpu_count(),
        "memory_gb": round(memory / 1024 / 1024),
        "virtual_machine": virtual.stdout.strip() or "none",
        "kernel": platform.release(),
        "docker": docker("version", "-f", "{{.Server.Version}}"),
        "load_before": os.getloadavg()[0],
    }


def _commit(*paths: str) -> str:
    """The commit measured, or the last one that changed these paths."""
    command = ["git", "log", "-1", "--format=%H", "--", *paths]
    done = subprocess.run(command, cwd=ROOT.parent, capture_output=True, text=True, check=True)
    return done.stdout.strip()


async def measure_all(chosen: Sequence[Program], repeats: int, idle: float) -> dict[str, Any]:
    address = gateway()
    server = ModelServer(SCENES)
    await server.start(address)
    bench = Bench(server, f"http://{address}:{server.port}", idle)
    samples: dict[str, list[dict[str, Any]]] = {program.key: [] for program in chosen}
    try:
        for repeat in range(repeats):
            # Every round starts with another program, so that none always runs first.
            order = [*chosen[repeat % len(chosen) :], *chosen[: repeat % len(chosen)]]
            for kind in READERS:
                for program in order:
                    found = read(kind, await bench.measure(program, kind), program)
                    samples[program.key].append({"kind": kind, "repeat": repeat, **found})
                    shown = {k: round(v, 1) for k, v in found.items() if isinstance(v, (int, float))}
                    print(
                        repeat + 1,
                        kind,
                        program.key,
                        found.get("problem") or shown,
                        file=sys.stderr,
                        flush=True,
                    )
    finally:
        await server.stop()
    return samples


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--idle", type=float, default=15, help="seconds of the quiet window")
    parser.add_argument("--only", nargs="*", help="measure only these programs")
    parser.add_argument("--out", type=Path, required=True, help="write the result file here")
    options = parser.parse_args()
    known = programs()
    if unknown := set(options.only or []) - set(known):
        parser.error(f"unknown programs: {', '.join(sorted(unknown))}")
    chosen = [
        replace(program, version=f"{source_version()}, main at {_commit('crates', 'Cargo.lock')[:7]}")
        if program.from_source
        else program
        for key, program in known.items()
        if not options.only or key in options.only
    ]
    described = machine()
    for program in chosen:
        build(program)
    samples = asyncio.run(measure_all(chosen, options.repeats, options.idle))
    result = {
        "schema": 1,
        "measured_at": datetime.now(UTC).isoformat(timespec="seconds"),
        "commit": _commit(),
        "machine": described,
        "repeats": options.repeats,
        "idle_seconds": options.idle,
        "terminal": "120x40",
        "model": MODEL,
        "tokenizer": f"{tokens.REPOSITORY}@{tokens.REVISION[:7]}",
        "programs": {
            program.key: {
                "label": program.label,
                "version": program.version,
                "download_bytes": None if program.from_source else download_bytes(program),
                "summary": summary(samples[program.key]),
                "samples": samples[program.key],
            }
            for program in chosen
        },
    }
    options.out.parent.mkdir(parents=True, exist_ok=True)
    options.out.write_text(json.dumps(result, indent=1) + "\n")
    print(options.out)


if __name__ == "__main__":
    main()
