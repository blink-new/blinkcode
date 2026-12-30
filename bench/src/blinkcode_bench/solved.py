"""The part of docs/benchmarks.md about solved tasks, made from the books of finished runs."""

from __future__ import annotations

import json
from collections.abc import Mapping, Sequence
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from . import analysis, answers
from .analysis import Analysis, ArmResult, Design, Interval

OURS = "blinkcode"
_SETS = {
    "held_out": "Held-out tasks: nobody looked at them before this run",
    "development": "Development tasks: we tuned on these",
}


def add(run: Path, results: Path) -> Path:
    """Copies a run's design and book to the results, without the paths of the machine it ran on."""
    target = results / run.name
    target.mkdir(parents=True, exist_ok=True)
    for name in ("run.json", "trials.jsonl"):
        text = (run / name).read_text(encoding="utf-8")
        for private in (str(run.resolve()), str(Path.home())):
            text = text.replace(private, "~")
        (target / name).write_text(text, encoding="utf-8")
    if verdicts := answers.reviewed(run):
        (target / "reviewed.json").write_text(json.dumps(verdicts, indent=1) + "\n", encoding="utf-8")
    return target


def load(folder: Path) -> tuple[Design, dict[str, Any], list[dict[str, Any]]]:
    described = json.loads((folder / "run.json").read_text())
    lines = [json.loads(line) for line in (folder / "trials.jsonl").read_text().splitlines()]
    design = Design(
        arms=tuple(described["arms"]),
        models=(described["model"],),
        tasks=tuple((task["benchmark"], task["name"]) for task in described["tasks"]),
        repeats=described["repeats"],
    )
    return design, described, [line for line in lines if line["event"] == "ended"]


def _percent(interval: Interval | None) -> str:
    if interval is None:
        return "—"
    return f"{interval.estimate:.0%} ({interval.low:.0%} to {interval.high:.0%})"


def _points(interval: Interval) -> str:
    return f"{interval.estimate * 100:+.1f} ({interval.low * 100:+.1f} to {interval.high * 100:+.1f})"


def _row(cells: Sequence[str]) -> str:
    return f"| {' | '.join(cells)} |"


def _table(head: Sequence[str], rows: Sequence[Sequence[str]]) -> list[str]:
    return [_row(head), _row(["---", *["---:"] * (len(head) - 1)]), *map(_row, rows), ""]


def _arm_row(name: str, arm: ArmResult, benchmarks: Sequence[str]) -> list[str]:
    counts = [
        arm.outcomes.get(kind, 0) for kind in ("solved", "failed", "looked_up", "harness_failed", "timed_out")
    ]
    return [
        name,
        f"**{arm.solve_rate:.1%}**",
        *(f"{arm.by_benchmark[benchmark]:.1%}" for benchmark in benchmarks),
        *(f"{count:,}" for count in counts),
        f"{arm.lost_to_provider:,}",
        f"{arm.lost_to_machine:,}",
        f"{arm.without_score:,}",
        f"${arm.cost_usd:.3f}",
        f"{arm.agent_seconds / 60:.1f}",
    ]


def _comparisons(found: Analysis, labels: Mapping[str, str]) -> list[str]:
    head = [f"{labels[OURS]} against", "Points solved more", "p", "Its cost", "Its time", "Verdict"]
    rows = []
    for comparison in found.comparisons:
        p = comparison.p if comparison.p_corrected is None else comparison.p_corrected
        kind = "" if comparison.primary else " (secondary)"
        cost, time = _percent(comparison.cost), _percent(comparison.time)
        rows.append(
            [
                labels[comparison.rival] + kind,
                _points(comparison.solved),
                f"{p:.3f}",
                cost,
                time,
                comparison.verdict,
            ]
        )
    return _table(head, rows)


def section(folder: Path) -> list[str]:
    """One run. An unfinished one is named as such and shows no number."""
    design, described, rows = load(folder)
    labels = {key: f"{arm['label']} {arm['version']}" for key, arm in described["arms"].items()}
    title = [f"### {_SETS[described['set']]}", ""]
    if not rows:
        return [*title, "**Not measured yet.**", ""]
    rows, unread = answers.apply(rows, answers.reviewed(folder))
    if unread:
        said = f"{len(unread)} solved trials show signs of a looked-up answer and nobody has read them"
        return [*title, f"**No result yet:** {said}, such as `{unread[0]}`.", ""]
    date = datetime.fromtimestamp(rows[0]["at"], UTC).date().isoformat()
    try:
        found = analysis.analyse(design, rows, OURS)
    except analysis.Incomplete as reason:
        return [*title, f"**Not finished:** {reason}. A run with missing trials shows no result.", ""]
    benchmarks = sorted({benchmark for benchmark, _ in design.tasks})
    head = ["", "Solved", *benchmarks, "solved", "failed", "looked up", "harness failed", "out of time"]
    head += ["provider failed", "machine failed", "no score", "Dollars a trial", "Minutes a trial"]
    lines = [
        *title,
        f"{described['model']} at effort {described['effort']}, {date}: {len(design.tasks)} tasks, "
        f"{design.repeats} tries of each by every harness.",
        "",
        *_table(head, [_arm_row(labels[arm], found.arms[arm], benchmarks) for arm in design.arms]),
        "The task's container is the only sandbox. Without a person to ask, the harnesses ran like this: "
        + "; ".join(f"{labels[key]}: {arm['unattended']}" for key, arm in described["arms"].items())
        + ".",
        "",
    ]
    if found.comparisons:
        lines += _comparisons(found, labels)
        said = analysis.claims(found, design, labels, date, described["set"] == "held_out")
        lines += ["**What this shows:**", "", *(f"- {claim}" for claim in said), ""]
    else:
        lines += ["Blink Code isn't part of this run.", ""]
    source = f"../bench/results/runs/{folder.name}"
    return [
        *lines,
        f"Every trial: [`trials.jsonl`]({source}/trials.jsonl). Settings: [`run.json`]({source}/run.json).",
        "",
    ]


def newest(results: Path) -> list[Path]:
    """The latest run of each set, the held-out one first."""
    by_set: dict[str, Path] = {}
    for file in sorted(results.glob("*/run.json")):
        by_set[json.loads(file.read_text())["set"]] = file.parent
    return [by_set[name] for name in _SETS if name in by_set]


def document(results: Path) -> str:
    runs = newest(results)
    if not runs:
        return "**Not measured yet.** No paid run has been made.\n"
    return "\n".join(line for folder in runs for line in section(folder))
