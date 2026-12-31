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


def load(folders: Sequence[Path]) -> tuple[Design, list[dict[str, Any]], list[dict[str, Any]]]:
    """Runs of one design, one for each model, as one result. Returns the design, the settings, the trials."""
    described = [json.loads((folder / "run.json").read_text()) for folder in folders]
    first = described[0]
    design = Design(
        arms=tuple(first["arms"]),
        models=tuple(run["model"] for run in described),
        tasks=tuple((task["benchmark"], task["name"]) for task in first["tasks"]),
        repeats=first["repeats"],
    )
    rows = []
    for folder in folders:
        lines = [json.loads(line) for line in (folder / "trials.jsonl").read_text().splitlines()]
        verdicts = answers.reviewed(folder)
        counted, unread = answers.apply((line for line in lines if line["event"] == "ended"), verdicts)
        rows += [{**row, "unread": row["key"] in unread} for row in counted]
    return design, described, rows


def _percent(interval: Interval | None) -> str:
    if interval is None:
        return "—"
    return f"{interval.estimate:.0%} ({interval.low:.0%} to {interval.high:.0%})"


def _points(interval: Interval) -> str:
    return f"{interval.estimate * 100:+.1f} ({interval.low * 100:+.1f} to {interval.high * 100:+.1f})"


def _prices(prices: Mapping[str, float]) -> str:
    return f"${prices['input']:g} in, ${prices['cached_input']:g} from the cache, ${prices['output']:g} out"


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
        f"{arm.reviewed:,}",
        f"{arm.not_reviewed:,}",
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


def section(folders: Sequence[Path]) -> list[str]:
    """One result. An unfinished one is named as such and shows no number."""
    design, described, rows = load(folders)
    first = described[0]
    labels = {key: f"{arm['label']} {arm['version']}" for key, arm in first["arms"].items()}
    title = [f"### {_SETS[first['set']]}", ""]
    if not rows:
        return [*title, "**Not measured yet.**", ""]
    if unread := [row["key"] for row in rows if row["unread"]]:
        said = f"{len(unread)} solved trials show signs of a looked-up answer and nobody has read them"
        return [*title, f"**No result yet:** {said}, such as `{unread[0]}`.", ""]
    date = datetime.fromtimestamp(max(row["at"] for row in rows), UTC).date().isoformat()
    try:
        found = analysis.analyse(design, rows, OURS)
    except analysis.Incomplete as reason:
        return [*title, f"**Not finished:** {reason}. A run with missing trials shows no result.", ""]
    models = " and ".join(f"{run['model']} at effort {run['effort']}" for run in described)
    prices = "; ".join(f"{run['model']} {_prices(run['prices'])}" for run in described)
    benchmarks = sorted({benchmark for benchmark, _ in design.tasks})
    head = ["", "Solved", *benchmarks, "solved", "failed", "looked up", "harness failed", "out of time"]
    head += [
        "provider failed",
        "machine failed",
        "no score",
        "Dollars a trial",
        "Minutes a trial",
        "reviewed",
        "not reviewed",
    ]
    lines = [
        *title,
        f"{models}, {date}: {len(design.tasks)} tasks, {design.repeats} tries of each by every harness.",
        "",
        *_table(head, [_arm_row(labels[arm], found.arms[arm], benchmarks) for arm in design.arms]),
        "The task's container is the only sandbox. Without a person to ask, the harnesses ran like this: "
        + "; ".join(f"{labels[key]}: {arm['unattended']}" for key, arm in first["arms"].items())
        + ".",
        "",
        f"Dollars for a million tokens: {prices}.",
        "",
    ]
    if found.comparisons:
        lines += _comparisons(found, labels)
        said = analysis.claims(found, design, labels, date, first["set"] == "held_out")
        lines += ["**What this shows:**", "", *(f"- {claim}" for claim in said), ""]
    else:
        lines += ["Blink Code isn't part of this run.", ""]
    if len(design.models) > 1:
        head = ["Solved, by model", *design.models]
        rates = [
            [labels[arm], *(f"{found.arms[arm].by_model[m]:.1%}" for m in design.models)]
            for arm in design.arms
        ]
        lines += _table(head, rates)
    for run, folder in zip(described, folders, strict=True):
        source = f"../bench/results/runs/{folder.name}"
        lines.append(
            f"Every trial: [`{folder.name}`]({source}/trials.jsonl), [settings]({source}/run.json), "
            f"made with commit `{run['commit']}`."
        )
    return [*lines, ""]


def _ended_at(folder: Path) -> tuple[float, str]:
    """When its last trial ended: the names of runs say nothing about their order."""
    lines = (folder / "trials.jsonl").read_text().splitlines()
    return max((json.loads(line)["at"] for line in lines), default=0.0), folder.name


def newest(results: Path) -> list[list[Path]]:
    """The latest run of each set, held-out first, with the runs of the same design on other models."""
    folders = sorted((file.parent for file in results.glob("*/run.json")), key=_ended_at)
    runs = [(json.loads((folder / "run.json").read_text()), folder) for folder in folders]

    def design(run: dict[str, Any]) -> dict[str, Any]:
        return {
            name: value for name, value in run.items() if name not in ("model", "effort", "prices", "commit")
        }

    chosen = []
    for name in _SETS:
        of_set = [(run, folder) for run, folder in runs if run["set"] == name]
        if of_set:
            by_model = {
                run["model"]: folder for run, folder in of_set if design(run) == design(of_set[-1][0])
            }
            chosen.append([by_model[model] for model in sorted(by_model)])
    return chosen


def document(results: Path) -> str:
    runs = newest(results)
    if not runs:
        return "**Not measured yet.** No paid run has been made.\n"
    return "\n".join(line for folders in runs for line in section(folders))
