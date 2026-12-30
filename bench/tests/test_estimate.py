"""What a run will cost, and that nothing is spent by asking."""

from __future__ import annotations

import dataclasses
import json

import pytest

from blinkcode_bench import compare, estimate, harbor_job, prices, sets, trials
from blinkcode_bench.prices import Tokens
from blinkcode_bench.sets import Task

MODEL = prices.model("deepseek-v4.1-flash-1214")
ARMS = [harbor_job.arms()[key] for key in ("claude-code", "pi")]


@pytest.fixture
def table(tmp_path):
    file = tmp_path / "token-use.json"
    file.write_text(
        json.dumps(
            {
                "public": {
                    "high": {"old": {"frugal": [1_000_000, 0, 0, 1800], "greedy": [3_000_000, 0, 0, 5400]}}
                },
                "totals": {"new": {"dollars": 0.5, "seconds": 3600}},
                "machines": {"old": {"cores": 2, "gib": 8}, "new": {"cores": 1, "gib": 1}},
            }
        )
    )
    return file


def ask(tasks, table, own=None, at_once=2, cloud=False):
    planned = trials.plan(ARMS, tasks, 1)
    return estimate.estimate(planned, MODEL, "high", at_once, own or {}, cloud, table)


def test_public_use_at_our_price(table):
    found = ask([Task("old", "t", "sha256:0")], table)
    # Two trials of 1 or 3 million fresh tokens at $0.30.
    assert (found.dollars, found.dollars_low, found.dollars_high) == pytest.approx((1.2, 0.6, 1.8))
    assert found.hours == pytest.approx(1.0)
    assert found.sandbox_dollars == 0


def test_our_own_measurement_comes_first(table):
    own = {("pi", "old"): estimate.Use(Tokens(input=100_000), 60)}
    found = ask([Task("old", "t", "sha256:0")], table, own)
    assert found.from_own_runs == 1
    assert found.dollars == pytest.approx(0.6 + 0.03)


def test_a_cloud_machine_costs_by_the_hour(table):
    found = ask([Task("old", "t", "sha256:0")], table, cloud=True)
    assert found.sandbox_dollars == pytest.approx(2 * (2 * 0.1419 + 8 * 0.024))


def test_what_nobody_measured_is_named_and_not_guessed(table):
    found = ask([Task("new", "t", "sha256:0"), Task("strange", "t", "sha256:0")], table)
    assert found.dollars == pytest.approx(1.0)
    assert found.unknown == ("strange",)
    assert "NOT INCLUDED" in compare.announce(found, 0, False)


def test_every_benchmark_of_both_sets_has_a_measured_cost():
    for name in ("development", "held_out"):
        planned = trials.plan(ARMS, sets.listed(name), 1)
        found = estimate.estimate(planned, MODEL, "high", 4, {}, cloud=True)
        assert found.unknown == ()
        assert 0 < found.dollars_low <= found.dollars <= found.dollars_high


def test_the_public_table_counts_only_known_costs_of_development_tasks():
    row = {
        "model": estimate.PUBLIC_MODEL, "effort": "high", "benchmark": "old", "harness": "h", "task": "t",
        "verdict": "pass", "cost_known": "yes", "calls": "3", "trial_s": "10",
        "input_tokens": "100", "cached_tokens": "50", "output_tokens": "10",
    }  # fmt: skip
    rows = [
        row,
        {**row, "input_tokens": "300", "verdict": "fail"},
        {**row, "cost_known": "no", "input_tokens": "9999"},
        {**row, "task": "held-out", "input_tokens": "9999"},
        {**row, "verdict": "infra-excluded", "input_tokens": "9999"},
    ]
    assert estimate.summarise(rows, {"old": {"t"}}) == {"high": {"old": {"h": [200, 50, 10, 10]}}}


ASK = ["--set", "development", "--model", MODEL.name, "--effort", "high", "--repeats", "3"]


def test_asking_for_the_cost_runs_and_writes_nothing(tmp_path, capsys, monkeypatch):
    monkeypatch.setattr(compare, "run", lambda *_: pytest.fail("a dry run must not run"))
    compare.main([*ASK, "--arms", "claude-code", "--out", str(tmp_path / "run")])
    said = capsys.readouterr().out
    assert "210 trials to run" in said and "Nothing was run" in said and "hours" in said
    assert not (tmp_path / "run").exists()


def test_spending_needs_both_limits(tmp_path):
    with pytest.raises(SystemExit):
        compare.main([*ASK, "--out", str(tmp_path), "--spend", "--limit", "5"])


def test_the_held_out_set_needs_its_flag_to_be_run(tmp_path, monkeypatch):
    monkeypatch.setattr(compare, "run", lambda *_: pytest.fail("it must stay closed"))
    ask = ["--set", "held_out", *ASK[2:], "--out", str(tmp_path), "--spend", "--limit", "5", "--hours", "1"]
    with pytest.raises(SystemExit, match="one final run"):
        compare.main(ask)


def test_a_run_writes_down_its_list_prices_and_commit_before_the_first_trial(tmp_path, monkeypatch):
    """F-0666: the list of tasks is fixed before the first run, and the folder says what it was made with."""
    seen = {}

    async def stopped(options, model, planned):
        seen.update(json.loads((options.out / "run.json").read_text()), trials=len(planned))

    monkeypatch.setattr(compare, "run", stopped)
    monkeypatch.setattr(harbor_job, "harbor", lambda: None)
    ask = [*ASK, "--arms", "pi", "--out", str(tmp_path), "--spend", "--limit", "5", "--hours", "1"]
    compare.main(ask)
    assert [task["name"] for task in seen["tasks"]] == [task.name for task in sets.listed("development")]
    assert all(task["ref"].startswith("sha256:") for task in seen["tasks"])
    assert seen["prices"] == {name: getattr(MODEL, name) for name in ("input", "cached_input", "output")}
    assert seen["commit"] == sets.commit() and seen["arms"]["pi"]["version"]
    # A later commit goes on with the same run; other prices would be another one.
    monkeypatch.setattr(sets, "commit", lambda: "later")
    compare.main(ask)
    monkeypatch.setattr(prices, "model", lambda _: dataclasses.replace(MODEL, output=9.0))
    with pytest.raises(SystemExit, match="other settings: prices"):
        compare.main(ask)


def test_a_folder_never_holds_two_designs(tmp_path):
    compare.settle(tmp_path, {"model": "a", "repeats": 3})
    compare.settle(tmp_path, {"model": "a", "repeats": 3})
    with pytest.raises(SystemExit, match="other settings: repeats"):
        compare.settle(tmp_path, {"model": "a", "repeats": 5})
