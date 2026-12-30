"""The task lists: the rule on data with a known answer, and the list that was written down."""

from __future__ import annotations

import json
from collections import Counter

import pytest

from blinkcode_bench import sets


def row(task, verdict, harness="a", model=sets.MODELS[0], benchmark="terminal-bench-2.1"):
    return {
        "task": task,
        "verdict": verdict,
        "harness": harness,
        "model": model,
        "effort": "high",
        "benchmark": benchmark,
    }


def test_a_pass_rate_counts_every_harness_once():
    rows = [row("t", "pass"), *[row("t", "fail", harness="b")] * 9]
    assert sets.pass_rates(rows, "terminal-bench-2.1", sets.MODELS) == {"t": 0.5}


def test_a_pass_rate_leaves_out_broken_runs_and_other_models():
    rows = [row("t", "pass"), row("t", "infra-excluded"), row("t", "fail", model="other/model")]
    assert sets.pass_rates(rows, "terminal-bench-2.1", sets.MODELS) == {"t": 1.0}


def test_the_split_keeps_the_rule_and_is_the_same_every_time():
    old = {f"t{number:03d}": f"sha256:{number}" for number in range(100)}
    listed = {
        "terminal-bench-2.1": old,
        "terminal-bench-4.1": {"new": "sha256:n"},
        "deep-swe": {f"s{number:03d}": f"sha256:s{number}" for number in range(50)},
    }
    rates = {name: int(name[1:]) / 100 for name in old}
    usable = {f"s{number:03d}" for number in range(45)}
    first = sets.split(listed, rates, usable)
    assert first == sets.split(listed, dict(reversed(rates.items())), usable)
    tuned = [task for task in first["development"] if task["benchmark"] == "terminal-bench-2.1"]
    assert len(tuned) == 40
    assert all(0.15 <= task["public_pass_rate"] <= 0.85 for task in tuned)
    assert Counter(task["benchmark"] for task in first["held_out"]) == {
        "deep-swe": 15,
        "terminal-bench-4.1": 1,
    }


def test_the_written_list_is_whole_and_no_task_is_in_both_sets():
    written = sets._read(sets.FILE)
    named = {
        name: {(task["benchmark"], task["name"]) for task in found} for name, found in written["sets"].items()
    }
    assert Counter(benchmark for benchmark, _ in named["development"]) == {
        "terminal-bench-2.1": 40,
        "deep-swe": 30,
    }
    assert Counter(benchmark for benchmark, _ in named["held_out"]) == {
        "deep-swe": 78,
        "terminal-bench-4.1": 66,
    }
    assert not named["development"] & named["held_out"]
    assert all(task["ref"].startswith("sha256:") for found in written["sets"].values() for task in found)


def test_a_changed_list_is_refused(tmp_path):
    written = json.loads(sets.FILE.read_text())
    written["sets"]["development"][0], written["sets"]["held_out"][0] = (
        written["sets"]["held_out"][0],
        written["sets"]["development"][0],
    )
    changed = tmp_path / "tasks.json"
    changed.write_text(json.dumps(written))
    with pytest.raises(RuntimeError, match="was changed"):
        sets.tasks("development", file=changed)


@pytest.mark.parametrize(
    "given", [{}, {"open_held_out": True}, {"open_held_out": True, "why": "  "}, {"why": "x"}]
)
def test_the_held_out_tasks_stay_closed_without_a_flag_and_a_reason(tmp_path, given):
    log = tmp_path / "uses.jsonl"
    with pytest.raises(sets.Refused):
        sets.tasks("held_out", uses=log, **given)
    assert not log.exists()


def test_every_opening_is_written_down(tmp_path):
    log = tmp_path / "uses.jsonl"
    for reason in ("the final run", "its second half"):
        assert len(sets.tasks("held_out", open_held_out=True, why=reason, uses=log)) == 144
    lines = [json.loads(line) for line in log.read_text().splitlines()]
    assert [line["why"] for line in lines] == ["the final run", "its second half"]
    assert all(line["at"] and line["commit"] and len(line["tasks"]) == 64 for line in lines)
