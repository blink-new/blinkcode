"""Blink Code against itself: a change is an arm of its own, and what is counted is what happened."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from blinkcode_bench import compare, harbor_job, source, trials, variants
from blinkcode_bench.sets import Task

OURS = harbor_job.arms()["blinkcode"]


def test_a_variant_is_the_same_arm_with_other_words():
    made = variants.variant(OURS, "many-edits,edit-list,review.when=never,models.m.remindToCheck=false")
    assert made.key == "blinkcode+many-edits,edit-list,review.when=never,models.m.remindToCheck=false"
    assert made.kwargs["measure"] == "many-edits,edit-list"
    wanted = {"review": {"when": "never"}, "models": {"m": {"remindToCheck": False}}}
    assert made.kwargs["settings"] == wanted
    assert {name: made.kwargs[name] for name in OURS.kwargs} == OURS.kwargs
    assert "measure" not in OURS.kwargs, "the arm itself stays as it is"
    for wrong in ("", "Larger Reads", "a,,b", "x; rm"):
        with pytest.raises(ValueError):
            variants.variant(OURS, wrong)


def test_a_setting_goes_beside_those_of_the_run():
    base = {"providers": {"bench": 1}, "models": {"m": {"contextWindow": 5}}}
    made = variants.merged(base, {"models": {"m": {"remindToCheck": False}}, "review": {"when": "never"}})
    assert made["models"] == {"m": {"contextWindow": 5, "remindToCheck": False}}
    assert made["providers"] == {"bench": 1} and made["review"] == {"when": "never"}


def test_all_variants_run_the_same_program_side_by_side(tmp_path):
    program = tmp_path / "blinkcode"
    program.write_bytes(b"x")
    arms = [OURS, variants.variant(OURS, "larger-reads"), harbor_job.arms()["pi"]]
    ready = source.with_program(arms, program)
    assert ready[0].kwargs["sha256"] == ready[1].kwargs["sha256"]
    assert "sha256" not in ready[2].kwargs
    planned = trials.plan(ready[:2], [Task("b", "one", "r")], 4)
    firsts = [trial.arm.key for trial in planned[::2]]
    assert firsts == ["blinkcode", "blinkcode+larger-reads"] * 2, "they take turns in going first"


def step(*calls, source="agent"):
    return {"source": source, "tool_calls": [{"function_name": n, "arguments": a} for n, a in calls]}


def test_what_an_agent_did_is_counted(tmp_path):
    file = tmp_path / "trajectory.json"
    several = {"file_path": "a", "edits": [{}, {}, {}]}
    helper = {"steps": [step(("Read", {"file_path": "a"}))]}
    steps = [
        step(source="user"),
        step(("Read", {}), ("Bash", {"command": "sed -n 1,9p a"}), ("Bash", {"command": "ls"})),
        # An edit without a list is one edit.
        step(("Edit", {"file_path": "a", "old_string": "x", "new_string": "y"}), ("Edit", several)),
        step(),
    ]
    file.write_text(json.dumps({"steps": steps, "subagent_trajectories": [helper]}))
    assert variants.habits(file) == {
        "answers": 4, "tools": 6, "edits": 4, "answers_with_edits": 1, "reads": 2, "sed_reads": 1,
    }  # fmt: skip
    assert variants.habits(None) == {}


def test_a_ratio_weighs_every_task_alike():
    base = {"short": [10.0, 10.0], "long": [1000.0, 1000.0]}
    found = variants.ratio(base, {"short": [5.0, 5.0], "long": [1000.0, 1000.0]})
    assert found.estimate == pytest.approx(0.5**0.5)
    assert found.low == pytest.approx(found.high), "no spread, no doubt"
    noisy = variants.ratio({"a": [10.0, 20.0, 40.0]}, {"a": [10.0, 20.0, 40.0]})
    assert noisy.low < 1 < noisy.high and str(noisy).startswith("+0% (-")
    assert variants.ratio(base, {"other": [1.0]}) is None


def row(arm, calls, **more):
    return {
        "arm": arm,
        "task": "t",
        "score": 1,
        "calls": calls,
        "agent_seconds": 9.0,
        "cost_usd": 0.1,
        **more,
    }


def test_the_report_compares_with_the_program_as_it_is():
    rows = [row("blinkcode", 20), row("blinkcode", 20), row("blinkcode+larger-reads", 10, reads=3)]
    rows.append(row("blinkcode", 99, score=None))
    lines = variants.report(rows).splitlines()
    assert lines[2].startswith("| blinkcode | 2 of 2 | 20 |")
    assert lines[3].startswith("| larger-reads | 1 of 1 | -50% (-50% to -50%) | +0%")
    with pytest.raises(SystemExit):
        variants.report(rows[2:3])


ASK = ["--model", "deepseek-v4.1-flash-1214", "--effort", "low", "--repeats", "2"]


def test_a_comparison_can_be_of_a_few_tasks_and_costs_nothing_to_ask(tmp_path, capsys):
    ask = [*ASK, "--set", "development", "--arms", "blinkcode", "--out", str(tmp_path / "run")]
    ask += ["--variants", "many-edits,edit-list", "larger-reads", "--tasks", "pypi-server"]
    compare.main(ask)
    assert capsys.readouterr().out.startswith("6 trials to run")
    assert not (tmp_path / "run").exists()
    with pytest.raises(SystemExit, match="nonsense"):
        compare.main([*ask[:-1], "nonsense"])


def test_nobody_picks_among_the_held_out_tasks(tmp_path):
    ask = [*ASK, "--set", "held_out", "--out", str(tmp_path), "--tasks", "pypi-server"]
    with pytest.raises(SystemExit):
        compare.main(ask)


def test_the_words_reach_the_program(tmp_path):
    pytest.importorskip("harbor", reason="needs the group `harbor`")
    import asyncio
    from types import SimpleNamespace

    from blinkcode_bench.blinkcode_agent import BlinkCode

    asked = []
    agent = BlinkCode.__new__(BlinkCode)
    agent._measure, agent._more, agent._sizes, agent._effort = (
        "larger-reads",
        {"review": {"when": "never"}},
        {},
        None,
    )
    agent._model = lambda: "m"

    class Seen(BlinkCode):
        model_connection = SimpleNamespace(env={"KEY": "k"}, model_api_format=None, execution_base_url="u")
        environment_logs_dir = Path("/logs")

        async def _upload_config_text(self, *_, **__): ...

        async def exec_as_agent(self, _, command, env):
            asked.append((command, env))

    agent.__class__ = Seen
    asyncio.run(BlinkCode.run.__wrapped__(agent, "do it", None, None))
    [(command, env)] = asked
    assert env == {"KEY": "k", "BLINKCODE_MEASURE": "larger-reads"}
    assert '"review": {"when": "never"}' in command
