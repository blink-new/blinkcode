"""The jobs a swarm is measured on. Each has several parts that can be done and checked apart. Thirty are
small, of five to eight parts, which one agent does in a few minutes; the large ones have twenty and more.


    uv run python -m blinkcode_bench.swarm_tasks write                          # before the first run only
    uv run --group harbor python -m blinkcode_bench.swarm_tasks prove --out /tmp/jobs   # real containers

They are ours and public, checks included, because no public benchmark holds jobs of this kind. So a result
says so beside its number, their containers have no internet, and the checks come in after the agent ended.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import sys
from collections.abc import Sequence
from pathlib import Path

from . import harbor_job
from .sets import BENCH, Refused, Task

FOLDER = BENCH / "swarm" / "tasks"
LARGE = BENCH / "swarm" / "large"
#: The hash of every task, written down before the first run.
LIST = FOLDER.with_name("tasks.json")
BENCHMARK = "swarm-jobs"


def found() -> list[Task]:
    """The tasks as they are in the folders now, the large ones last."""
    folders = [*sorted(FOLDER.iterdir()), *sorted(LARGE.iterdir())]
    return [Task.local(BENCHMARK, folder) for folder in folders if folder.is_dir()]


def is_large(task: Task) -> bool:
    return (BENCH / task.path).parent == LARGE


def tasks() -> list[Task]:
    """The tasks that were written down. One that was changed, added or taken away is refused."""
    listed = json.loads(LIST.read_text(encoding="utf-8"))
    now = {task.name: task for task in found()}
    if changed := sorted(
        name for name in {*listed, *now} if name not in now or listed.get(name) != now[name].ref
    ):
        raise Refused(f"not as in {LIST.name}: {', '.join(changed)}")
    return list(now.values())


def write() -> None:
    LIST.write_text(json.dumps({task.name: task.ref for task in found()}, indent=1) + "\n", encoding="utf-8")


async def rewards(agent: str, chosen: Sequence[Task], out: Path, at_once: int) -> dict[str, float | None]:
    """What the graders give one of Harbor's own agents that needs no model: `oracle`, who runs the
    reference solution, or `nop`, who does nothing."""
    job = {
        "job_name": agent,
        "jobs_dir": str(out),
        "n_samples": 1,
        "n_concurrent_trials": at_once,
        "retry": {"max_retries": 1},
        "environment": {"type": "docker"},
        "agents": [{"name": agent}],
        "tasks": [task.for_harbor() for task in chosen],
    }
    await harbor_job.run(job, out / "home", "")
    given = {}
    for file in (out / agent).glob("*/result.json"):
        result = json.loads(file.read_text(encoding="utf-8"))
        rewards = (result.get("verifier_result") or {}).get("rewards") or {}
        given[result["task_name"].rpartition("/")[2]] = rewards.get("reward")
    return {task.name: given.get(task.name) for task in chosen}


async def prove(chosen: Sequence[Task], out: Path, at_once: int) -> list[str]:
    """The tasks whose own solution fails, or that are solved by doing nothing."""
    solved = await rewards("oracle", chosen, out, at_once)
    untouched = await rewards("nop", chosen, out, at_once)
    return [f"{name}: the solution gets {reward}" for name, reward in solved.items() if reward != 1] + [
        f"{name}: doing nothing gets {reward}" for name, reward in untouched.items() if reward != 0
    ]


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("what", choices=("write", "check", "prove"))
    parser.add_argument("--tasks", nargs="+", help="only these")
    parser.add_argument("--out", type=Path, help="the folder of the proof")
    parser.add_argument("--at-once", type=int, default=4)
    options = parser.parse_args()
    if options.what == "write":
        return write()
    chosen = [task for task in tasks() if not options.tasks or task.name in options.tasks]
    if options.what == "prove":
        if options.out is None:
            parser.error("a proof needs --out")
        if problems := asyncio.run(prove(chosen, options.out.resolve(), options.at_once)):
            sys.exit("\n".join(problems))
    print(f"{len(chosen)} tasks are in order")


if __name__ == "__main__":
    main()
