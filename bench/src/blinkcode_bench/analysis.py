"""Who solves more, by how much, and what may be said about it.

**The measure** is the solve rate: the mean over repeats of a task, over the tasks of a benchmark, over the
benchmarks, and over the models. A benchmark with more tasks doesn't weigh more.

**Every planned trial is in it.** A harness that crashed or ran out of time has a 0 there. Where the provider
or the machine failed three times there is no score; such places are counted in a column of their own, and
the task then counts for neither side of a comparison. A run with missing trials is not analysed at all.

**A comparison** pairs the two arms by task. Repeats of one task are not independent, so they are averaged
first, and a task keeps its models together: the test flips the sign of whole tasks, and the interval draws
whole tasks, within each benchmark. The two primary comparisons are corrected with Holm's method.
"""

from __future__ import annotations

from collections import Counter, defaultdict
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass, field
from typing import Any, Literal

import numpy as np

from .trials import AGAIN, ATTEMPTS, COUNTED

DRAWS = 10_000
SEED = 20261230
#: The rivals named before the final run. Every other comparison is secondary.
PRIMARY = ("claude-code", "opencode")
#: An interval within this many points of zero, on both sides, shows that two arms are about the same.
NARROW = 0.05

Values = Mapping[tuple[str, str], Mapping[str, float]]


class Incomplete(Exception):
    """Trials are missing. Whoever they are missing from could gain by it."""


@dataclass(frozen=True)
class Design:
    """What was planned, written down before the run."""

    arms: tuple[str, ...]
    models: tuple[str, ...]
    #: (benchmark, task)
    tasks: tuple[tuple[str, str], ...]
    repeats: int


@dataclass(frozen=True)
class Interval:
    estimate: float
    low: float
    high: float


@dataclass
class ArmResult:
    solve_rate: float
    by_benchmark: dict[str, float]
    by_model: dict[str, float]
    outcomes: dict[str, int]
    #: Attempts lost to the provider or the machine; each was tried again.
    lost_to_provider: int
    lost_to_machine: int
    #: Places that still have no score after every attempt.
    without_score: int
    without_a_call: int
    cost_usd: float
    agent_seconds: float
    #: Receipt fields emitted by Blink Code, kept beside the score for ablations.
    reviewed: int
    not_reviewed: int


@dataclass
class Comparison:
    ours: str
    rival: str
    primary: bool
    solved: Interval
    p: float
    #: After Holm's correction; only for the primary comparisons.
    p_corrected: float | None
    by_model: dict[str, Interval]
    #: Our cost and time as a part of the rival's.
    cost: Interval | None
    time: Interval | None
    tasks: int
    verdict: str = ""


@dataclass
class Analysis:
    arms: dict[str, ArmResult]
    comparisons: list[Comparison]
    claims: list[str] = field(default_factory=list)


def _final(rows: Iterable[Mapping[str, Any]]) -> dict[tuple[str, ...], list[Mapping[str, Any]]]:
    """All attempts at each place of the design, oldest first."""
    places: dict[tuple[str, ...], list[Mapping[str, Any]]] = defaultdict(list)
    for row in rows:
        place = (row["arm"], row["model"], row["benchmark"], row["task"], str(row["repeat"]))
        places[place].append(row)
    return {place: sorted(found, key=lambda row: row["attempt"]) for place, found in places.items()}


def check(design: Design, places: Mapping[tuple[str, ...], Sequence[Mapping[str, Any]]]) -> None:
    """Every planned trial has a score, or was lost to others as often as the rule allows."""
    missing = []
    for arm in design.arms:
        for model in design.models:
            for benchmark, task in design.tasks:
                for repeat in range(design.repeats):
                    place = (arm, model, benchmark, task, str(repeat))
                    outcomes = [row["outcome"] for row in places.get(place, [])]
                    scored = sum(outcome in COUNTED for outcome in outcomes)
                    if scored > 1:
                        raise Incomplete(f"{' '.join(place)} has {scored} scores; one trial may count once")
                    if not scored and sum(outcome in AGAIN for outcome in outcomes) < ATTEMPTS:
                        missing.append(" ".join(place))
    if missing:
        raise Incomplete(f"{len(missing)} planned trials have no end yet, such as {missing[0]}")


def _means(places: Mapping[tuple[str, ...], Sequence[Mapping[str, Any]]], arm: str, name: str) -> Values:
    """For each task, the mean over repeats, by model. Only scored trials have one."""
    found: dict[tuple[str, str], dict[str, list[float]]] = defaultdict(lambda: defaultdict(list))
    for (its_arm, model, benchmark, task, _), attempts in places.items():
        if its_arm != arm:
            continue
        for row in attempts:
            if row["outcome"] in COUNTED and row.get(name) is not None:
                found[(benchmark, task)][model].append(float(row[name]))
    return {
        task: {model: float(np.mean(values)) for model, values in by_model.items()}
        for task, by_model in found.items()
    }


def _blocks(values: Sequence[Values], models: Sequence[str]) -> dict[str, np.ndarray]:
    """For each benchmark an array of side by task by model. A pair counts only where every side has it."""
    names = sorted(set.intersection(*(set(side) for side in values)))
    blocks: dict[str, list[np.ndarray]] = defaultdict(list)
    for benchmark, task in names:
        cell = np.array([[side[(benchmark, task)].get(model, np.nan) for model in models] for side in values])
        cell[:, np.isnan(cell).any(axis=0)] = np.nan
        if not np.isnan(cell).all():
            blocks[benchmark].append(cell)
    return {benchmark: np.stack(cells, axis=1) for benchmark, cells in blocks.items()}


def _mean(blocks: Iterable[np.ndarray]) -> np.ndarray:
    """Over tasks, then benchmarks, then models. The last two axes of a block are task and model."""
    per_benchmark = []
    for block in blocks:
        known = ~np.isnan(block)
        count = known.sum(axis=-2)
        total = np.where(known, block, 0).sum(axis=-2)
        per_benchmark.append(np.where(count > 0, total / np.maximum(count, 1), np.nan))
    by_model = np.nanmean(np.stack(per_benchmark), axis=0)
    return np.nanmean(by_model, axis=-1)


def sign_flip(blocks: Mapping[str, np.ndarray], draws: int = DRAWS, seed: int = SEED) -> float:
    """How often chance alone gives a gap this large, if it makes no difference which arm is which."""
    random = np.random.default_rng(seed)
    gaps = [block[0] - block[1] for block in blocks.values()]
    seen = abs(float(_mean(gaps)))
    flipped = []
    for gap in gaps:
        signs = random.choice([-1.0, 1.0], size=(draws, gap.shape[0], 1))
        flipped.append(signs * gap)
    # The tolerance keeps equal gaps equal in spite of rounding.
    larger = np.abs(_mean(flipped)) >= seen - 1e-12
    return float((larger.sum() + 1) / (draws + 1))


def _drawn(blocks: Mapping[str, np.ndarray], draws: int, seed: int) -> list[np.ndarray]:
    """Each benchmark with its tasks drawn anew, `draws` times: draw by side by task by model."""
    random = np.random.default_rng(seed)
    drawn = []
    for block in blocks.values():
        picks = random.integers(0, block.shape[1], size=(draws, block.shape[1]))
        drawn.append(np.moveaxis(block[:, picks, :], 0, 1))
    return drawn


def gap(blocks: Mapping[str, np.ndarray], draws: int = DRAWS, seed: int = SEED) -> Interval:
    sampled = _mean([block[:, 0] - block[:, 1] for block in _drawn(blocks, draws, seed)])
    low, high = np.nanpercentile(sampled, [2.5, 97.5])
    return Interval(float(_mean([block[0] - block[1] for block in blocks.values()])), float(low), float(high))


def ratio(blocks: Mapping[str, np.ndarray], draws: int = DRAWS, seed: int = SEED) -> Interval | None:
    """Our mean as a part of the rival's, for cost and time."""
    ours, rival = (_mean([block[side] for block in blocks.values()]) for side in (0, 1))
    if not rival > 0:
        return None
    drawn = _drawn(blocks, draws, seed)
    sampled = _mean([block[:, 0] for block in drawn]) / _mean([block[:, 1] for block in drawn])
    low, high = np.nanpercentile(sampled, [2.5, 97.5])
    return Interval(float(ours / rival), float(low), float(high))


def holm(p_values: Mapping[str, float]) -> dict[str, float]:
    corrected: dict[str, float] = {}
    largest = 0.0
    for place, (name, p) in enumerate(sorted(p_values.items(), key=lambda item: item[1])):
        largest = max(largest, min(1.0, (len(p_values) - place) * p))
        corrected[name] = largest
    return corrected


def _arm(
    design: Design, places: Mapping[tuple[str, ...], Sequence[Mapping[str, Any]]], arm: str
) -> ArmResult:
    mine = {place: rows for place, rows in places.items() if place[0] == arm}
    attempts = [row for rows in mine.values() for row in rows]
    scored = [row for row in attempts if row["outcome"] in COUNTED]
    blocks = _blocks([_means(places, arm, "score")], design.models)
    lost = Counter(row["outcome"] for row in attempts)
    planned = len(design.models) * len(design.tasks) * design.repeats
    return ArmResult(
        solve_rate=float(_mean([block[0] for block in blocks.values()])),
        by_benchmark={name: float(_mean([block[0]])) for name, block in blocks.items()},
        by_model={
            model: float(_mean([block[0][:, [place]] for block in blocks.values()]))
            for place, model in enumerate(design.models)
        },
        outcomes=dict(Counter(row["outcome"] for row in scored)),
        lost_to_provider=lost["provider_failed"],
        lost_to_machine=lost["machine_failed"],
        without_score=planned - len(scored),
        without_a_call=sum(row["calls"] == 0 for row in scored),
        cost_usd=float(np.mean([row["cost_usd"] for row in scored])),
        agent_seconds=float(
            np.mean([row["agent_seconds"] for row in scored if row.get("agent_seconds")] or [0])
        ),
        reviewed=sum(bool(row.get("receipt_reviewed")) for row in scored),
        not_reviewed=sum(row.get("receipt_not_reviewed") is not None for row in scored),
    )


def _compare(
    design: Design, places: Mapping[tuple[str, ...], Sequence[Mapping[str, Any]]], ours: str, rival: str
) -> Comparison:
    def blocks(name: str, models: Sequence[str]) -> dict[str, np.ndarray]:
        return _blocks([_means(places, arm, name) for arm in (ours, rival)], models)

    solved = blocks("score", design.models)
    times = blocks("agent_seconds", design.models)
    return Comparison(
        ours=ours,
        rival=rival,
        primary=rival in PRIMARY,
        solved=gap(solved),
        p=sign_flip(solved),
        p_corrected=None,
        by_model={model: gap(blocks("score", [model])) for model in design.models},
        cost=ratio(blocks("cost_usd", design.models)),
        time=ratio(times) if times else None,
        tasks=sum(block.shape[1] for block in solved.values()),
    )


Verdict = Literal["more", "fewer", "same for less", "about the same", "no difference detected"]


def verdict(found: Comparison) -> Verdict:
    p = found.p if found.p_corrected is None else found.p_corrected
    if p < 0.05 and found.solved.low > 0:
        return "more"
    if p < 0.05 and found.solved.high < 0:
        return "fewer"
    if found.solved.low >= -NARROW and found.solved.high <= NARROW:
        return "same for less" if found.cost and found.cost.high < 1 else "about the same"
    return "no difference detected"


def analyse(design: Design, rows: Iterable[Mapping[str, Any]], ours: str) -> Analysis:
    places = _final(rows)
    check(design, places)
    arms = {arm: _arm(design, places, arm) for arm in design.arms}
    # The rivals can be measured before our own arm is ready; then there is nothing to compare.
    rivals = [arm for arm in design.arms if arm != ours] if ours in design.arms else []
    comparisons = [_compare(design, places, ours, rival) for rival in rivals]
    corrected = holm({found.rival: found.p for found in comparisons if found.primary})
    for found in comparisons:
        found.p_corrected = corrected.get(found.rival)
        found.verdict = verdict(found)
    return Analysis(arms, comparisons)


def _points(interval: Interval) -> str:
    low, high = interval.low * 100, interval.high * 100
    return f"{interval.estimate * 100:+.1f} points, 95% interval {low:+.1f} to {high:+.1f}"


def claims(
    found: Analysis, design: Design, labels: Mapping[str, str], date: str, held_out: bool
) -> list[str]:
    """The sentences the result allows. Nothing stronger may be published."""
    if not held_out:
        return ["Development results on tasks used for tuning. They support no claim about other tasks."]
    models = " and ".join(design.models)
    where = f"with {models} on {len(design.tasks)} tasks we did not tune on ({date})"
    ours = next(iter({comparison.ours for comparison in found.comparisons}))
    name, rate = labels[ours], found.arms[ours].solve_rate
    primary = {comparison.rival: comparison for comparison in found.comparisons if comparison.primary}
    if set(primary) != set(PRIMARY):
        return [
            f"No claim: the run lacks {' and '.join(sorted(labels[r] for r in set(PRIMARY) - set(primary)))}."
        ]
    if all(comparison.verdict == "more" for comparison in primary.values()):
        rivals = " and ".join(
            f"{labels[rival]} ({found.arms[rival].solve_rate:.1%}; {_points(comparison.solved)})"
            for rival, comparison in primary.items()
        )
        return [f"{name} solves more tasks than {rivals} {where}: {rate:.1%}."]
    lines = []
    for rival, comparison in primary.items():
        other, points = labels[rival], _points(comparison.solved)
        if comparison.verdict == "more":
            lines.append(f"{name} solves more tasks than {other} {where}: {points}.")
        elif comparison.verdict == "fewer":
            lines.append(f"{name} solves fewer tasks than {other} {where}: {points}.")
        elif comparison.verdict == "same for less" and comparison.cost:
            less = f"{1 - comparison.cost.estimate:.0%}"
            lines.append(f"{name} gives the same results as {other} at {less} lower cost {where}: {points}.")
        elif comparison.verdict == "about the same":
            lines.append(f"{name} and {other} solve about as many tasks {where}: {points}.")
        else:
            lines.append(f"No difference detected between {name} and {other} {where}: {points}.")
        alone = [model for model, gap_there in comparison.by_model.items() if gap_there.low > 0]
        if comparison.verdict != "more" and alone and len(design.models) > 1:
            lines.append(
                f"With {' and '.join(alone)} alone the interval against {other} is above 0. Secondary."
            )
    return lines
