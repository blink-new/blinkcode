"""The statistics on made-up runs whose true answer is known."""

from __future__ import annotations

import itertools

import numpy as np
import pytest

from blinkcode_bench import analysis
from blinkcode_bench.analysis import Comparison, Design, Interval

BENCHMARKS = {"deep-swe": 78, "terminal-bench-4.1": 66}
TASKS = tuple((name, f"{name}-{number}") for name, count in BENCHMARKS.items() for number in range(count))
ARMS = ("blinkcode", "claude-code", "opencode")
LABELS = {"blinkcode": "Blink Code", "claude-code": "Claude Code", "opencode": "OpenCode"}
MODELS = ("m1", "m2", "m3")


def row(arm, model, task, repeat, outcome, attempt=1, cost=1.0, seconds=100.0, calls=5):
    counted = outcome in analysis.COUNTED
    return {
        "arm": arm,
        "model": model,
        "benchmark": task[0],
        "task": task[1],
        "repeat": repeat,
        "attempt": attempt,
        "outcome": outcome,
        "score": (1 if outcome == "solved" else 0) if counted else None,
        "cost_usd": cost,
        "agent_seconds": seconds,
        "calls": calls,
    }


def made_up(seed, gains=None, repeats=5, crash=None, provider=None, cost=None, models=MODELS, tasks=TASKS):
    """Runs of arms with a known chance to solve each task: its own difficulty plus the arm's gain."""
    random = np.random.default_rng(seed)
    gains, crash, provider, cost = gains or {}, crash or {}, provider or {}, cost or {}
    rows = []
    for model, task in itertools.product(models, tasks):
        base = random.beta(1.2, 1.2)
        for arm, repeat in itertools.product(ARMS, range(repeats)):
            chance = min(1.0, max(0.0, base + gains.get(arm, 0)))
            for attempt in range(1, analysis.ATTEMPTS + 1):
                # The provider breaks without looking at who would have solved the task.
                if random.random() < provider.get(arm, 0):
                    rows.append(row(arm, model, task, repeat, "provider_failed", attempt))
                    continue
                crashed = random.random() < crash.get(arm, 0)
                outcome = "harness_failed" if crashed else "solved" if random.random() < chance else "failed"
                rows.append(row(arm, model, task, repeat, outcome, attempt, cost=cost.get(arm, 1.0)))
                break
    return Design(ARMS, tuple(models), tuple(tasks), repeats), rows


def against(found, rival) -> Comparison:
    return next(comparison for comparison in found.comparisons if comparison.rival == rival)


def test_a_true_gain_is_found_with_its_size():
    design, rows = made_up(1, gains={"blinkcode": 0.10})
    found = against(analysis.analyse(design, rows, "blinkcode"), "claude-code")
    # The gain is cut off for tasks that are already solved nearly always, so it is a little under 0.10.
    assert 0.06 < found.solved.estimate < 0.12
    assert found.solved.low > 0 and found.p_corrected < 0.01 and found.verdict == "more"


def test_a_harness_that_crashes_often_does_not_gain_from_it():
    """The fault of the first version: it left crashed trials out, so crashing cost nothing."""
    design, rows = made_up(2, crash={"claude-code": 0.4})
    found = analysis.analyse(design, rows, "blinkcode")
    steady, crashing = found.arms["blinkcode"], found.arms["claude-code"]
    assert crashing.solve_rate == pytest.approx(steady.solve_rate * 0.6, abs=0.04)
    assert against(found, "claude-code").verdict == "more"
    assert against(found, "opencode").verdict != "more"
    assert crashing.outcomes["harness_failed"] > 700
    # Without its crashes the same harness would look as good as the steady one.
    kept = [r["score"] for r in rows if r["arm"] == "claude-code" and r["outcome"] in ("solved", "failed")]
    assert np.mean(kept) == pytest.approx(steady.solve_rate, abs=0.04)


def test_our_own_crashes_cost_us_as_much_as_a_rivals_cost_it():
    design, rows = made_up(2, crash={"blinkcode": 0.4})
    assert against(analysis.analyse(design, rows, "blinkcode"), "claude-code").verdict == "fewer"


def test_failures_of_the_provider_move_no_score_and_are_shown():
    design, rows = made_up(3, provider={"claude-code": 0.3})
    found = analysis.analyse(design, rows, "blinkcode")
    assert abs(against(found, "claude-code").solved.estimate) < 0.03
    assert found.arms["claude-code"].lost_to_provider > 700
    assert found.arms["claude-code"].without_score == pytest.approx(0.3**3 * 144 * 15, rel=0.4)
    assert found.arms["blinkcode"].lost_to_provider == found.arms["blinkcode"].without_score == 0


def test_without_a_true_gap_chance_finds_one_as_rarely_as_it_says():
    """False alarms stay near 5%, and the interval holds the truth about 95% of the time."""
    alarms = covered = 0
    runs = 300
    for seed in range(runs):
        design, rows = made_up(1000 + seed, repeats=2, models=("m1",), tasks=TASKS[::3])
        places = analysis._final(rows)
        blocks = analysis._blocks([analysis._means(places, arm, "score") for arm in ARMS[:2]], design.models)
        alarms += analysis.sign_flip(blocks, draws=400, seed=seed) < 0.05
        interval = analysis.gap(blocks, draws=400, seed=seed)
        covered += interval.low <= 0 <= interval.high
    assert 0.02 < alarms / runs < 0.085
    assert 0.90 < covered / runs < 0.98


def test_repeats_of_a_task_are_not_taken_for_new_tasks():
    """Copying every trial ten times adds no knowledge about other tasks."""
    design, rows = made_up(5, gains={"blinkcode": 0.05}, repeats=1, models=("m1",))
    copied = [{**r, "repeat": copy} for r in rows for copy in range(10)]
    more = Design(design.arms, design.models, design.tasks, 10)
    once, tenfold = (
        against(analysis.analyse(d, r, "blinkcode"), "opencode") for d, r in ((design, rows), (more, copied))
    )
    assert once.p == tenfold.p and once.solved == tenfold.solved


def test_both_benchmarks_weigh_the_same():
    """Ours solves everything in one benchmark, the rival nothing anywhere: half, not 78 of 144."""
    rows = [
        row(arm, "m1", task, 0, "solved" if arm == "blinkcode" and task[0] == "deep-swe" else "failed")
        for arm in ARMS
        for task in TASKS
    ]
    found = analysis.analyse(Design(ARMS, ("m1",), TASKS, 1), rows, "blinkcode")
    assert found.arms["blinkcode"].solve_rate == pytest.approx(0.5)
    assert against(found, "opencode").solved.estimate == pytest.approx(0.5)


def test_the_sign_flip_agrees_with_counting_every_case():
    gaps = np.array([1.0, 1, 1, 0.5, 0.5, -0.5, 1, 1])
    every = [abs(np.mean(gaps * signs)) for signs in itertools.product((-1, 1), repeat=len(gaps))]
    exact = np.mean(np.array(every) >= abs(gaps.mean()) - 1e-12)
    block = np.stack([gaps, np.zeros(8)])[:, :, None]
    assert analysis.sign_flip({"b": block}, draws=200_000) == pytest.approx(exact, rel=0.05)


def test_holm():
    assert analysis.holm({"a": 0.01, "b": 0.04}) == {"a": 0.02, "b": 0.04}
    assert analysis.holm({"a": 0.04, "b": 0.03}) == {"b": 0.06, "a": 0.06}


def test_a_run_with_a_missing_trial_is_not_analysed():
    design, rows = made_up(6, repeats=1, models=("m1",))
    with pytest.raises(analysis.Incomplete, match="1 planned trials have no end"):
        analysis.analyse(design, rows[1:], "blinkcode")
    with pytest.raises(analysis.Incomplete, match="has 2 scores"):
        analysis.analyse(design, [*rows, {**rows[0], "attempt": 2}], "blinkcode")


def test_cost_is_compared_over_all_scored_trials():
    design, rows = made_up(7, cost={"blinkcode": 0.6}, repeats=2)
    found = against(analysis.analyse(design, rows, "blinkcode"), "claude-code")
    assert found.cost.estimate == pytest.approx(0.6)
    assert found.cost.high < 1


def judged(low, high, p, cost=None) -> Comparison:
    middle = Interval((low + high) / 2, low, high)
    price = Interval(cost, cost - 0.05, cost + 0.05) if cost else None
    found = Comparison("blinkcode", "x", True, middle, p, p, {}, price, None, 144)
    found.verdict = analysis.verdict(found)
    return found


@pytest.mark.parametrize(
    ("found", "expected"),
    [
        (judged(0.01, 0.09, 0.02), "more"),
        # Above 0, but not after the correction.
        (judged(0.001, 0.09, 0.06), "no difference detected"),
        (judged(-0.09, -0.01, 0.02), "fewer"),
        (judged(-0.03, 0.04, 0.5, cost=0.7), "same for less"),
        (judged(-0.03, 0.04, 0.5, cost=0.98), "about the same"),
        (judged(-0.03, 0.06, 0.5, cost=0.7), "no difference detected"),
    ],
)
def test_the_verdict_follows_the_table_of_claims(found, expected):
    assert found.verdict == expected


def test_the_words_never_say_more_than_the_numbers():
    design, rows = made_up(8, gains={"blinkcode": 0.12, "opencode": 0.12})
    found = analysis.analyse(design, rows, "blinkcode")
    [first, second] = analysis.claims(found, design, LABELS, "2026-12-30", held_out=True)
    assert first.startswith(
        "Blink Code solves more tasks than Claude Code with m1 and m2 and m3 on 144 tasks"
    )
    assert "OpenCode" in second and "more tasks" not in second and "interval" in second

    design, rows = made_up(9, gains={"blinkcode": 0.15})
    [only] = analysis.claims(
        analysis.analyse(design, rows, "blinkcode"), design, LABELS, "2026-12-30", held_out=True
    )
    assert "Claude Code (" in only and "OpenCode (" in only

    [tuned] = analysis.claims(
        analysis.analyse(design, rows, "blinkcode"), design, LABELS, "2026-12-30", held_out=False
    )
    assert "tuning" in tuned and "solves more" not in tuned
