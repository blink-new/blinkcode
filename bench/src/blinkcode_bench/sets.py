"""Which public tasks are for tuning, and which nobody looks at until the end.

    uv run --group harbor python -m blinkcode_bench.sets make    # how sets/tasks.json came to be
    uv run python -m blinkcode_bench.sets check                  # it still is what was written down

The list was written down before any tuning. Changing it takes a new file, never an edit.
"""

from __future__ import annotations

import argparse
import asyncio
import csv
import gzip
import hashlib
import io
import json
import random
import statistics
import subprocess
import sys
import urllib.request
from collections import defaultdict
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, Literal

BENCH = Path(__file__).resolve().parents[2]
FILE = BENCH / "sets" / "tasks.json"
USES = FILE.with_name("held-out-uses.jsonl")

Name = Literal["development", "held_out"]

#: The exact published content of each benchmark, by its hash in Harbor's registry.
DATASETS = {
    "terminal-bench-2.1": (
        "terminal-bench/terminal-bench-2-1",
        "sha256:7d7bdc1cbedad549fc1140404bd4dc45e5fd0ea7c4186773687d177ad3a0699a",
    ),
    "terminal-bench-4.1": (
        "terminal-bench/terminal-bench",
        "sha256:5881c1b1c74a96f07baef00a7c869e09802704bc0dc912c870e7acccc11440da",
    ),
    "deep-swe": (
        "datacurve/deep-swe",
        "sha256:aaa82ceb8404dccc17689c9383f93dbcbc8f029a7601d2e3856a416f2cb89269",
    ),
}
#: Every trial of the public Harness Leaderboard, release v0.1.25.
TRIALS = "https://huggingface.co/buckets/harness-hub/harness-leaderboard/resolve/results/trials.csv.gz"
TRIALS_SHA256 = "5789f773b3d66a5d6ff57d08b6d26d35765b9481227958fde8d1e0bba1206537"
#: The model families we measure that the leaderboard has too.
MODELS = ("deepseek-ai/DeepSeek-V4.1-Flash", "zai-org/GLM-5.3-Flash")
MIDDLE = (0.15, 0.85)
SEED = 20261230
TERMINAL_BENCH_TASKS, DEEP_SWE_TASKS = 40, 30


@dataclass(frozen=True)
class Task:
    benchmark: str
    name: str
    #: The hash of the task's content, so that nobody runs a changed task by mistake.
    ref: str
    #: The folder of a task of our own, seen from `bench/`. Empty for one from Harbor's registry.
    path: str = ""

    @classmethod
    def local(cls, benchmark: str, folder: Path) -> Task:
        return cls(benchmark, folder.name, hash_of(folder), folder.relative_to(BENCH).as_posix())

    def check(self) -> None:
        """Harbor takes a folder as it is, so a changed one has to be noticed here."""
        if (found := hash_of(BENCH / self.path)) != self.ref:
            raise Refused(f"{self.path} was changed: it has the hash {found}, not {self.ref}")

    def for_harbor(self) -> dict[str, str]:
        if self.path:
            return {"path": str(BENCH / self.path)}
        return {"name": self.package.partition("@")[0], "ref": self.ref}

    @property
    def package(self) -> str:
        return f"{DATASETS[self.benchmark][0].split('/')[0]}/{self.name}@{self.ref}"


class Refused(Exception):
    """The held-out tasks stay closed without a clear word, and a changed task is not run."""


def hash_of(folder: Path) -> str:
    """One hash over the name, the right to run and the content of every file, the checks included."""
    whole = hashlib.sha256()
    files = sorted(path for path in folder.rglob("*") if path.is_file() or path.is_symlink())
    if not files:
        raise Refused(f"{folder} has no files")
    for path in files:
        if path.is_symlink():
            raise Refused(f"{path} is a link; a task holds only files")
        runs = "x" if path.stat().st_mode & 0o100 else "-"
        content = hashlib.sha256(path.read_bytes()).hexdigest()
        whole.update(f"{path.relative_to(folder).as_posix()}\0{runs}\0{content}\n".encode())
    return f"sha256:{whole.hexdigest()}"


def fingerprint(sets: Mapping[str, Sequence[Mapping[str, Any]]]) -> str:
    """One hash over which task, with which content, is in which set."""
    lines = sorted(
        f"{name} {task['benchmark']} {task['name']} {task['ref']}" for name in sets for task in sets[name]
    )
    return hashlib.sha256("\n".join(lines).encode()).hexdigest()


def pass_rates(rows: Iterable[Mapping[str, str]], benchmark: str, models: Sequence[str]) -> dict[str, float]:
    """How often each task passes: the mean over harness, model and effort, each counted once.

    Trials the leaderboard leaves out because the infrastructure failed are left out here too.
    """
    cells: dict[str, dict[tuple[str, ...], list[bool]]] = defaultdict(lambda: defaultdict(list))
    for row in rows:
        if row["benchmark"] == benchmark and row["model"] in models and row["verdict"] in ("pass", "fail"):
            cell = (row["harness"], row["model"], row["effort"])
            cells[row["task"]][cell].append(row["verdict"] == "pass")
    return {
        task: statistics.mean(statistics.mean(found) for found in by_cell.values())
        for task, by_cell in cells.items()
    }


def split(
    listed: Mapping[str, Mapping[str, str]], rates: Mapping[str, float], usable: set[str]
) -> dict[str, list[dict[str, Any]]]:
    """The whole rule. `listed` holds, for each benchmark, the content hash of every task."""

    def entry(benchmark: str, name: str, **more: Any) -> dict[str, Any]:
        return {"benchmark": benchmark, "name": name, "ref": listed[benchmark][name], **more}

    middle = sorted(task for task, rate in rates.items() if MIDDLE[0] <= rate <= MIDDLE[1])
    tuned = sorted(random.Random(SEED).sample(middle, TERMINAL_BENCH_TASKS))
    swe = sorted(usable & listed["deep-swe"].keys())
    tuned_swe = sorted(random.Random(SEED).sample(swe, DEEP_SWE_TASKS))
    old = "terminal-bench-2.1"
    return {
        "development": [
            *(entry(old, name, public_pass_rate=round(rates[name], 3)) for name in tuned),
            *(entry("deep-swe", name) for name in tuned_swe),
        ],
        "held_out": [
            *(entry("deep-swe", name) for name in swe if name not in tuned_swe),
            *(entry("terminal-bench-4.1", name) for name in sorted(listed["terminal-bench-4.1"])),
        ],
    }


def _public_trials() -> list[dict[str, str]]:
    with urllib.request.urlopen(TRIALS, timeout=120) as reply:
        data = reply.read()
    found = hashlib.sha256(data).hexdigest()
    if found != TRIALS_SHA256:
        raise RuntimeError(f"the public trial table has the hash {found}, expected {TRIALS_SHA256}")
    return list(csv.DictReader(io.StringIO(gzip.decompress(data).decode())))


async def _registry() -> dict[str, dict[str, str]]:
    from harbor.registry.client.package import PackageDatasetClient

    client = PackageDatasetClient()
    listed = {}
    for benchmark, (name, digest) in DATASETS.items():
        found = await client.get_dataset_metadata(f"{name}@{digest}")
        if found.version != digest:
            raise RuntimeError(f"{name} came back as {found.version}, expected {digest}")
        listed[benchmark] = {task.name: task.ref for task in found.task_ids}
    return listed


def make() -> dict[str, Any]:
    trials = _public_trials()
    # Of DeepSWE only the names are used: a task the leaderboard counts is one that can be graded.
    usable = {row["task"] for row in trials if row["benchmark"] == "deep-swe"}
    listed = asyncio.run(_registry())
    sets = split(listed, pass_rates(trials, "terminal-bench-2.1", MODELS), usable)
    return {
        "written": datetime.now(UTC).date().isoformat(),
        "sha256": fingerprint(sets),
        "seed": SEED,
        "rule": {
            "development": f"{TERMINAL_BENCH_TASKS} Terminal-Bench 2.1 tasks drawn from those that pass "
            f"{MIDDLE[0]:.0%} to {MIDDLE[1]:.0%} of the time in the public runs of {' and '.join(MODELS)}, "
            f"and {DEEP_SWE_TASKS} DeepSWE tasks drawn from those the public leaderboard counts",
            "held_out": "The other DeepSWE tasks the leaderboard counts, and all of Terminal-Bench 4.1",
        },
        "datasets": {name: f"{package}@{digest}" for name, (package, digest) in DATASETS.items()},
        "public_trials": {"url": TRIALS, "sha256": TRIALS_SHA256},
        "sets": sets,
    }


def _read(file: Path) -> dict[str, Any]:
    written = json.loads(file.read_text())
    found = fingerprint(written["sets"])
    if found != written["sha256"]:
        raise RuntimeError(f"{file} was changed: its tasks have the hash {found}, not {written['sha256']}")
    return written


def listed(name: Name, file: Path = FILE) -> list[Task]:
    """The names alone, to count what a run would cost. A run takes `tasks`."""
    return [Task(task["benchmark"], task["name"], task["ref"]) for task in _read(file)["sets"][name]]


def commit() -> str:
    """Names the code of this checkout; it ends with `-dirty` if files were changed after the commit."""
    done = subprocess.run(
        ["git", "describe", "--always", "--dirty", "--abbrev=40"],
        cwd=FILE.parent, capture_output=True, text=True, check=True,
    )  # fmt: skip
    return done.stdout.strip()


def tasks(
    name: Name, *, open_held_out: bool = False, why: str = "", file: Path = FILE, uses: Path = USES
) -> list[Task]:
    """The tasks of a set. The held-out set opens only on request, and every opening is written down."""
    written = _read(file)
    if name == "held_out":
        if not open_held_out or not why.strip():
            raise Refused(
                "These tasks are for one final run, after the code is frozen. "
                "Pass --open-held-out with a reason if this is that run."
            )
        line = {
            "at": datetime.now(UTC).isoformat(timespec="seconds"),
            "commit": commit(),
            "why": why.strip(),
            "tasks": written["sha256"],
        }
        with uses.open("a", encoding="utf-8") as log:
            log.write(json.dumps(line) + "\n")
    return listed(name, file)


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("action", choices=("make", "check"))
    if parser.parse_args().action == "make":
        if FILE.exists():
            sys.exit(f"{FILE} is written down already. A new list needs a new file and a reason.")
        FILE.parent.mkdir(exist_ok=True)
        FILE.write_text(json.dumps(make(), indent=1) + "\n")
    written = _read(FILE)
    counts = {name: len(found) for name, found in written["sets"].items()}
    print(f"{FILE.name}: {counts}, sha256 {written['sha256']}")


if __name__ == "__main__":
    main()
