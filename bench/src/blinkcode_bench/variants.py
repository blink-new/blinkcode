"""Blink Code against itself with one thing changed.

Each change is an arm of its own in one run, so that all of them do a task side by side and take turns in
going first. The time of day and the load of the provider then hit all of them alike.

    uv run --group harbor python -m blinkcode_bench.compare --set development --arms blinkcode \\
        --variants many-edits,edit-list larger-reads --tasks kv-store-grpc pypi-server ...
    uv run python -m blinkcode_bench.variants results/runs/fewer-calls

A variant is a list of words with commas. `review.when=never` is a setting. A word without `=` is one that
`BLINKCODE_MEASURE` knows: a change of the program that is off until it has shown that it is worth it.
"""

from __future__ import annotations

import argparse
import dataclasses
import json
import math
import re
import statistics
from collections import defaultdict
from collections.abc import Iterable, Mapping, Sequence
from pathlib import Path
from typing import Any

import numpy as np

from .harbor_job import Arm

_WORD = re.compile(r"[a-z][a-z-]*|[A-Za-z][\w.-]*=[\w.-]+")
_SHELLS = frozenset({"bash", "shell", "exec", "exec_command", "shell_command"})
DRAWS, SEED = 10_000, 20261230


def variant(ours: Arm, words: str) -> Arm:
    """Our arm with these changes, under a name that says them."""
    settings: dict[str, Any] = {}
    measure = []
    for word in words.split(","):
        if not _WORD.fullmatch(word):
            raise ValueError(f"{word!r} is neither a word such as larger-reads nor a setting such as a.b=c")
        path, is_setting, value = word.partition("=")
        if not is_setting:
            measure.append(word)
            continue
        *outer, name = path.split(".")
        place = settings
        for part in outer:
            place = place.setdefault(part, {})
        place[name] = _value(value)
    more = {"settings": settings, "measure": ",".join(measure)}
    return dataclasses.replace(
        ours,
        key=f"{ours.key}+{words}",
        label=f"{ours.label} with {words.replace(',', ', ')}",
        kwargs={**ours.kwargs, **{name: value for name, value in more.items() if value}},
    )


def _value(text: str) -> Any:
    try:
        return json.loads(text)
    except ValueError:
        return text


def merged(base: Mapping[str, Any], more: Mapping[str, Any]) -> dict[str, Any]:
    """`base` with the values of `more`, at any depth."""
    result = dict(base)
    for name, value in more.items():
        old = result.get(name)
        both = isinstance(old, Mapping) and isinstance(value, Mapping)
        result[name] = merged(old, value) if both else value
    return result


def habits(trajectory: Path | None) -> dict[str, int]:
    """How a harness worked, from its trajectory with its subagents. Empty if there is none."""
    if trajectory is None:
        return {}
    found = dict.fromkeys(("answers", "tools", "edits", "answers_with_edits", "reads", "sed_reads"), 0)
    waiting = [json.loads(trajectory.read_text(encoding="utf-8"))]
    while waiting:
        part = waiting.pop()
        waiting += part.get("subagent_trajectories") or []
        for step in part.get("steps") or []:
            if step.get("source") != "agent":
                continue
            calls = [
                (str(call.get("function_name", "")).lower(), call.get("arguments"))
                for call in step.get("tool_calls") or []
            ]
            edits = sum(_edits(arguments) for name, arguments in calls if name == "edit")
            found["answers"] += 1
            found["tools"] += len(calls)
            found["edits"] += edits
            found["answers_with_edits"] += edits > 0
            found["reads"] += sum(name == "read" for name, _ in calls)
            found["sed_reads"] += sum(
                name in _SHELLS and "sed -n" in json.dumps(arguments) for name, arguments in calls
            )
    return found


def _edits(arguments: Any) -> int:
    """One call changes one place, or all those in its list."""
    several = arguments.get("edits") if isinstance(arguments, dict) else None
    return max(1, len(several)) if isinstance(several, list) else 1


@dataclasses.dataclass(frozen=True)
class Ratio:
    """The variant as a part of the program as it is: 0.85 is 15% less."""

    estimate: float
    low: float
    high: float

    def __str__(self) -> str:
        percent = [f"{(value - 1) * 100:+.0f}%" for value in (self.estimate, self.low, self.high)]
        return "{} ({} to {})".format(*percent)


def ratio(base: Mapping[str, Sequence[float]], other: Mapping[str, Sequence[float]]) -> Ratio | None:
    """Of the typical trial, by task: a task that takes long weighs no more than a short one.

    The trials of each task are drawn anew, not the tasks. So this speaks of these tasks, and not of others.
    """
    tasks = [task for task in base if other.get(task) and base[task]]
    if not tasks:
        return None
    draw = np.random.default_rng(SEED)
    gaps = np.zeros(DRAWS)
    middle = 0.0
    for task in tasks:
        sides = [np.log(np.asarray(side[task], dtype=float)) for side in (other, base)]
        middle += float(sides[0].mean() - sides[1].mean()) / len(tasks)
        drawn = [side[draw.integers(0, len(side), (DRAWS, len(side)))].mean(axis=1) for side in sides]
        gaps += (drawn[0] - drawn[1]) / len(tasks)
    low, high = np.quantile(gaps, [0.025, 0.975])
    return Ratio(math.exp(middle), math.exp(low), math.exp(high))


def report(rows: Iterable[Mapping[str, Any]], ours: str = "blinkcode") -> str:
    """A table with a line for each arm, the program as it is first."""
    by_arm: dict[str, list[Mapping[str, Any]]] = defaultdict(list)
    for row in rows:
        if row.get("score") is not None and row.get("calls"):
            by_arm[row["arm"]].append(row)
    if ours not in by_arm:
        raise SystemExit(f"No scored trial of {ours} to compare with.")

    def by_task(arm: str, name: str) -> dict[str, list[float]]:
        found = defaultdict(list)
        for row in by_arm[arm]:
            if row.get(name):
                found[row["task"]].append(float(row[name]))
        return found

    columns = {"Calls": "calls", "Seconds": "agent_seconds", "Dollars": "cost_usd"}
    head = ["", "Solved", *columns, "Edits in an answer that edits", "`Read`", "`sed -n`"]
    lines = [f"| {' | '.join(head)} |", f"|---|{'---:|' * (len(head) - 1)}"]
    for arm in sorted(by_arm, key=lambda key: (key != ours, key)):
        trials = by_arm[arm]
        cells = [arm.removeprefix(f"{ours}+"), f"{sum(row['score'] for row in trials)} of {len(trials)}"]
        for name in columns.values():
            if arm == ours:
                cells.append(f"{statistics.median(row.get(name) or 0 for row in trials):.4g}")
            else:
                cells.append(str(ratio(by_task(ours, name), by_task(arm, name)) or "—"))
        edits, answers = (sum(row.get(name, 0) for row in trials) for name in ("edits", "answers_with_edits"))
        cells.append(f"{edits / answers:.2f}" if answers else "—")
        cells += [
            f"{sum(row.get(name, 0) for row in trials) / len(trials):.1f}" for name in ("reads", "sed_reads")
        ]
        lines.append(f"| {' | '.join(cells)} |")
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("run", type=Path, help="the folder of a run")
    lines = (parser.parse_args().run / "trials.jsonl").read_text(encoding="utf-8").splitlines()
    print(report(row for row in map(json.loads, lines) if row["event"] == "ended"))


if __name__ == "__main__":
    main()
