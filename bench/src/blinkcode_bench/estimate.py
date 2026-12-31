"""Dollars and hours of a run before it starts, from what real runs used.

    uv run python -m blinkcode_bench.estimate make    # how token-use.json came to be

Our own finished trials come first. Where there are none, the public leaderboard's trials with the older
DeepSeek V4.1 Flash stand in: tokens and times are theirs, prices are ours.
"""

from __future__ import annotations

import argparse
import json
import statistics
from collections import defaultdict
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import sets
from .prices import Model, Tokens
from .trials import COUNTED, Ledger, Planned

FILE = Path(__file__).resolve().parents[2] / "token-use.json"
PUBLIC_MODEL = "deepseek-ai/DeepSeek-V4.1-Flash"
#: List prices of a cloud sandbox (Modal, https://modal.com/pricing, read 2026-12-30), dollars an hour.
CORE_HOUR, GIB_HOUR = 0.1419, 0.024
_KINDS = ("input_tokens", "cached_tokens", "output_tokens")


@dataclass(frozen=True)
class Use:
    """What one trial uses."""

    tokens: Tokens
    seconds: float


@dataclass(frozen=True)
class Estimate:
    trials: int
    dollars: float
    #: With the most and the least frugal harness of the source.
    dollars_low: float
    dollars_high: float
    sandbox_dollars: float
    hours: float
    #: How many of the trials rest on our own runs.
    from_own_runs: int
    unknown: tuple[str, ...]


def _mean(uses: Sequence[Use]) -> Use:
    parts = zip(
        *((use.tokens.input, use.tokens.cached, use.tokens.output, use.seconds) for use in uses), strict=True
    )
    a, b, c, seconds = (statistics.mean(part) for part in parts)
    return Use(Tokens(round(a), round(b), round(c)), seconds)


def _pack(use: Use) -> list[int]:
    return [use.tokens.input, use.tokens.cached, use.tokens.output, round(use.seconds)]


def _unpack(row: Sequence[int]) -> Use:
    return Use(Tokens(*row[:3]), row[3])


def summarise(rows: Iterable[Mapping[str, str]], tuned: Mapping[str, set[str]]) -> dict[str, Any]:
    """Mean use for each effort, benchmark and harness, over the tasks of the development set only."""
    found: dict[tuple[str, str, str], dict[str, list[Use]]] = defaultdict(lambda: defaultdict(list))
    for row in rows:
        known = (
            row["model"] == PUBLIC_MODEL and row["cost_known"] == "yes" and row["verdict"] in ("pass", "fail")
        )
        if not known or row["task"] not in tuned.get(row["benchmark"], ()) or not float(row["calls"] or 0):
            continue
        used = Tokens(*(int(float(row[kind])) for kind in _KINDS))
        place = (row["effort"], row["benchmark"], row["harness"])
        found[place][row["task"]].append(Use(used, float(row["trial_s"])))
    packed: dict[str, Any] = defaultdict(lambda: defaultdict(dict))
    for (effort, benchmark, harness), by_task in sorted(found.items()):
        packed[effort][benchmark][harness] = _pack(_mean([_mean(uses) for uses in by_task.values()]))
    return packed


def make() -> dict[str, Any]:
    tuned: dict[str, set[str]] = defaultdict(set)
    for task in sets.tasks("development"):
        tuned[task.benchmark].add(task.name)
    return {
        "what": "Mean of a trial: input tokens (cached ones included), cached tokens, output tokens, seconds",
        "source": f"{sets.TRIALS} (sha256 {sets.TRIALS_SHA256[:16]}), {PUBLIC_MODEL}, development tasks only",
        "public": summarise(sets._public_trials(), tuned),
        # The public board gives totals only: 330 trials for $69, 39 minutes each, at effort max.
        "totals": {
            "terminal-bench-4.1": {
                "dollars": round(69 / 330, 3),
                "seconds": 39 * 60,
                "source": "https://www.tbench.ai/, DeepSeek V4.1 Flash 1214 in Claude Code, read 2026-12-30",
            }
        },
        # Means of the task files; for Terminal-Bench 2.1 and DeepSWE those of the development set.
        "machines": {
            "terminal-bench-2.1": {"cores": 1.2, "gib": 3.05},
            "terminal-bench-4.1": {"cores": 3.4, "gib": 7.2},
            "deep-swe": {"cores": 2, "gib": 8},
        },
    }


def own_use(folders: Iterable[Path], model: str, effort: str) -> dict[tuple[str, str], Use]:
    """Mean use by arm and benchmark, from the books of our finished runs."""
    found: dict[tuple[str, str], list[Use]] = defaultdict(list)
    for folder in folders:
        for ended in Ledger(folder / "trials.jsonl").ended.values():
            for line in ended:
                if (
                    line["outcome"] in COUNTED
                    and (line["model"], line["effort"]) == (model, effort)
                    and line["calls"]
                ):
                    use = Use(Tokens(*(line[kind] for kind in _KINDS)), line.get("trial_seconds") or 0)
                    found[(line["arm"], line["benchmark"])].append(use)
    return {place: _mean(uses) for place, uses in found.items()}


def estimate(
    planned: Sequence[Planned],
    model: Model,
    effort: str,
    at_once: int,
    own: Mapping[tuple[str, str], Use],
    cloud: bool,
    file: Path = FILE,
) -> Estimate:
    """What the trials still to be run will cost. A benchmark nobody has measured is named, never guessed."""
    written = json.loads(file.read_text())
    public = written["public"].get(effort) or written["public"]["high"]
    middle = low = high = sandbox = seconds = 0.0
    from_own = 0
    unknown = set()
    for trial in planned:
        benchmark = trial.task.benchmark
        # A variant of an arm costs about what the arm does.
        if mine := own.get((trial.arm.key, benchmark)) or own.get((trial.arm.key.split("+")[0], benchmark)):
            cost, lowest, highest, lasts = model.dollars(mine.tokens), None, None, mine.seconds
            from_own += 1
        elif benchmark in public:
            uses = [_unpack(row) for row in public[benchmark].values()]
            costs = [model.dollars(use.tokens) for use in uses]
            cost, lowest, highest = statistics.mean(costs), min(costs), max(costs)
            lasts = statistics.mean(use.seconds for use in uses)
        elif benchmark in written["totals"]:
            total = written["totals"][benchmark]
            cost, lowest, highest, lasts = total["dollars"], None, None, total["seconds"]
        else:
            unknown.add(benchmark)
            continue
        middle += cost
        low += cost if lowest is None else lowest
        high += cost if highest is None else highest
        seconds += lasts
        machine = written["machines"][benchmark]
        sandbox += lasts / 3600 * (machine["cores"] * CORE_HOUR + machine["gib"] * GIB_HOUR) * cloud
    return Estimate(
        trials=len(planned),
        dollars=middle,
        dollars_low=low,
        dollars_high=high,
        sandbox_dollars=sandbox,
        hours=seconds / 3600 / max(1, min(at_once, len(planned))),
        from_own_runs=from_own,
        unknown=tuple(sorted(unknown)),
    )


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("action", choices=("make",))
    parser.parse_args()
    FILE.write_text(json.dumps(make(), indent=1) + "\n")
    print(FILE)


if __name__ == "__main__":
    main()
