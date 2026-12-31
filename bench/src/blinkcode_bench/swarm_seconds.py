"""Where the seconds of a swarm went, read from the session's own file."""

from __future__ import annotations

import json
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any


@dataclass(frozen=True)
class Seconds:
    """Of one swarm. The four phases follow each other and add up to nearly all of it."""

    plan: float
    parts: float
    look: float
    repairs: float
    #: The longest single part. When it is most of `parts`, the split is wrong and not the swarm.
    longest: float
    longest_name: str
    #: What all writers took together. One agent alone has to do at least the same work.
    writing: float
    #: How long parts that could have begun waited for a place, all together.
    waiting: float
    #: Joining the parts and running their checks, all together.
    landing: float
    sent_back: int
    #: What the program said before the start: the seconds of the swarm and of one agent.
    said: tuple[float, float] | None

    def __str__(self) -> str:
        told = f"; said before: swarm {self.said[0]:.0f}, one agent {self.said[1]:.0f}" if self.said else ""
        return (
            f"plan {self.plan:.0f} + parts {self.parts:.0f} + look {self.look:.0f} + repairs "
            f"{self.repairs:.0f}; longest part {self.longest:.0f} ({self.longest_name}), all writing "
            f"{self.writing:.0f}, waiting for a place {self.waiting:.0f}, landing {self.landing:.1f}, "
            f"sent back {self.sent_back}{told}"
        )


def read_lines(file: Path) -> list[dict[str, Any]]:
    """The steps of the swarm. A last line that was cut off when the run was killed is left out."""
    text = file.read_text(encoding="utf-8", errors="replace")
    whole = text.splitlines() if text.endswith("\n") else text.splitlines()[:-1]
    return [json.loads(line) for line in whole if '"type":"swarm"' in line]


def seconds(lines: Iterable[Mapping[str, Any]]) -> Seconds | None:
    """`None` for a swarm that never came to its end."""
    steps = [(line["at"] / 1000, line) for line in lines if line.get("type") == "swarm"]

    def first(name: str) -> float | None:
        return next((at for at, line in steps if line["step"] == name), None)

    begin, plan, end = first("planning"), first("proposed"), first("finished")
    if begin is None or plan is None or end is None:
        return None
    looked = first("reviewing")
    seen = first("reviewed") or end
    # Without a look the parts end where what follows them begins.
    parted = looked or seen
    after = {task["name"]: task.get("after", []) for task in _plan(steps).get("tasks", [])}
    writing: dict[str, float] = {}
    waiting = landing = 0.0
    landed: dict[str, float] = {}
    since: dict[str, float] = {}
    begun: set[str] = set()
    for at, line in steps:
        task, step = line.get("task"), line["step"]
        if not isinstance(task, str) or at > parted:
            continue
        if step == "task_started":
            if task not in begun:
                begun.add(task)
                waiting += at - max([plan, *(landed.get(name, plan) for name in after.get(task, []))])
            since[task] = at
        elif step == "task_checking" and task in since:
            writing[task] = writing.get(task, 0.0) + at - since[task]
            since[task] = at
        elif step in ("task_landed", "task_returned") and task in since:
            landing += at - since[task]
            landed[task] = at
    name = max(writing, key=writing.__getitem__, default="")
    both = _plan(steps).get("estimate")
    return Seconds(
        plan=plan - begin,
        parts=parted - plan,
        look=seen - parted,
        repairs=end - seen,
        longest=writing.get(name, 0.0),
        longest_name=name,
        writing=sum(writing.values()),
        waiting=waiting,
        landing=landing,
        sent_back=sum(line["step"] == "task_returned" for _, line in steps),
        said=(both["swarm_seconds"], both["alone_seconds"]) if both else None,
    )


def _plan(steps: Iterable[tuple[float, Mapping[str, Any]]]) -> Mapping[str, Any]:
    return next((line["plan"] for _, line in steps if line["step"] == "started"), {})
