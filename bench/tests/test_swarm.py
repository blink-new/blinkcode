"""The comparison of a swarm: its terms, its words, and the script that plays its agents."""

from __future__ import annotations

import dataclasses
import json

import pytest

from blinkcode_bench import prices, prove, script, swarm, swarm_tasks
from blinkcode_bench.analysis import Incomplete
from blinkcode_bench.wire import Item, Request, ToolSpec

TASKS = swarm_tasks.tasks()


def rows(**arms):
    """One scored trial for each job and arm. An arm is (share of jobs solved, seconds, dollars)."""
    made = []
    for arm, (share, seconds, dollars) in arms.items():
        for number, task in enumerate(TASKS):
            solved = number < round(share * len(TASKS))
            made.append(
                {
                    "arm": arm.replace("_", "-"),
                    "model": arm,
                    "benchmark": task.benchmark,
                    "task": task.name,
                    "repeat": 0,
                    "attempt": 1,
                    "outcome": "solved" if solved else "failed",
                    "score": int(solved),
                    "agent_seconds": seconds,
                    "cost_usd": dollars,
                    "calls": 9,
                }
            )
    return made


def said(found):
    return [answer.holds for answer in swarm.answers(found)]


def test_a_swarm_is_worth_it_only_when_every_term_holds():
    good = rows(swarm=(0.9, 100, 0.10), one_worker=(0.9, 150, 0.04), lead_alone=(0.9, 200, 0.2))
    found = swarm.measure(good, TASKS, 1)
    assert said(found) == [True] * 5
    text = swarm.table(found, swarm.arms("a", "b"), {"swarm": 2})
    assert "A swarm is worth it" in text and "a model may have seen them" in text
    for change, at in [
        ({"swarm": (0.8, 100, 0.10)}, {0, 3}),
        ({"one_worker": (0.9, 149, 0.04)}, {1}),
        ({"one_worker": (0.9, 150, 0.039)}, {2}),
        ({"lead_alone": (0.95, 200, 0.2)}, {3}),
        ({"lead_alone": (0.9, 200, 0.19)}, {4}),
    ]:
        usual = {"swarm": (0.9, 100, 0.10), "one_worker": (0.9, 150, 0.04), "lead_alone": (0.9, 200, 0.2)}
        found = swarm.measure(rows(**{**usual, **change}), TASKS, 1)
        assert {place for place, holds in enumerate(said(found)) if not holds} == at, change
        assert "A swarm is NOT worth it" in swarm.table(found, swarm.arms("a", "b"), {})


def test_a_result_that_could_turn_around_says_so():
    made = rows(swarm=(0.9, 100, 0.1), one_worker=(0.9, 160, 0.05), lead_alone=(0.9, 200, 0.3))
    for number, row in enumerate(made):
        if row["arm"] == "one-worker":
            row["agent_seconds"] = 20 if number % 2 else 300
    [_, time, cost, *_] = swarm.answers(swarm.measure(made, TASKS, 1))
    assert time.holds and not time.is_sure and "more runs could turn it around" in str(time)
    assert cost.is_sure and "2.00 times" in str(cost) and "turn it around" not in str(cost)


def test_no_result_comes_of_a_run_with_holes():
    made = rows(swarm=(1, 1, 1), one_worker=(1, 1, 1), lead_alone=(1, 1, 1))
    with pytest.raises(Incomplete):
        swarm.measure(made[1:], TASKS, 1)


def test_the_arms_differ_in_nothing_but_the_agent_and_its_models():
    crowd, worker, lead = swarm.arms("strong", "cheap")
    assert (crowd.models, worker.models, lead.models) == (("strong", "cheap"), ("cheap",), ("strong",))
    same = {"key": "", "label": "", "models": ()}
    assert dataclasses.replace(worker, **same) == dataclasses.replace(lead, **same)
    assert crowd.kwargs == {**worker.kwargs, "worker": "cheap"} and crowd.version == worker.version


def test_errors_of_the_provider_are_counted_by_trial():
    met = [("swarm", "a"), ("swarm", "a"), ("lead-alone", "c")]
    calls = [{"arm": arm, "trial": trial, "provider_error": "429"} for arm, trial in met]
    calls.append({"arm": "swarm", "trial": "b"})
    assert swarm.errors_met(calls) == {"swarm": 1, "lead-alone": 1}


def test_every_job_has_a_plan_whose_parts_share_no_file():
    for task in TASKS:
        parts = swarm.parts_of(task)
        plan = swarm.plan_of(parts)
        names = [part["name"] for part in plan["tasks"]]
        assert len(set(names)) == len(parts) >= 5, task.name
        assert len({path for part in plan["tasks"] for path in part["files"]}) == 2 * len(parts), task.name
        late = [part for part in plan["tasks"] if part["after"]]
        assert [part["name"] for part in late] == {"notebook": ["commands"], "charts": ["chart"]}.get(
            task.name, []
        )
        assert all(set(part["after"]) == set(names) - {part["name"]} for part in late)


def asked(words, *tools, results=0):
    """A request of an agent with these tools that has had so many results."""
    schema = {"type": "object", "properties": {"command": {"type": "string"}}, "required": ["command"]}
    return Request(
        format="chat",
        model="m",
        stream=False,
        items=(Item("user", words), *(Item("tool_result", "ok") for _ in range(results))),
        tools=tuple(ToolSpec(name, schema) for name in tools),
        raw_tools=[],
        effort=None,
        max_output_tokens=None,
    )


def test_the_script_knows_who_asks():
    task = next(task for task in TASKS if task.name == "money")
    scenes = [scene for one in TASKS for scene in swarm.scenes(one)]
    job = (swarm_tasks.FOLDER / "money" / "instruction.md").read_text()
    lead = script.play(scenes, asked(f"You split one large job so that\n{job}", "Read", "ProposePlan"))
    assert lead.answer.call.name == "ProposePlan" and len(lead.answer.call.arguments["tasks"]) == 5
    words = f"You are one of several agents\n{job}\n# Your part: loans\n\nWrite it"
    first, second, last = (script.play(scenes, asked(words, "Bash", results=n)) for n in range(3))
    assert "money/loans.py" in first.answer.call.arguments["command"]
    assert second.answer.call.arguments["command"] == "python -m pytest -q tests/test_loans.py"
    assert last.answer.call is None and last.answer.text == "Done."
    review = f"You are the first to see it as a whole\n{job}\n## loans"
    assert script.play(scenes, asked(review, "ReportFindings")).answer.call.name == "ReportFindings"
    looked = script.play(scenes, asked(f"<task>\n{job}\n</task>\n\n{prove.REVIEW.when}", "Bash"))
    assert looked.answer.call is None and looked.answer.text.endswith("VERDICT: ok")
    alone = script.play(scenes, asked(job, "Bash"))
    assert "money/" in alone.answer.call.arguments["command"] and task.path.endswith("money")
    with pytest.raises(script.ScriptError):
        script.play(scenes, asked(f"You split one large job\n{job}", "Read"))


def test_nothing_is_paid_without_being_told_to(tmp_path, capsys):
    swarm.main(["--out", str(tmp_path / "run")])
    told = capsys.readouterr().out
    assert "90 trials" in told and "Nothing was run" in told and not (tmp_path / "run").exists()
    few = ["--arms", "swarm", "one-worker", "--tasks", "money", "charts", "caches", "--repeats", "1"]
    swarm.main(["--out", str(tmp_path / "run"), *few])
    assert "6 trials" in capsys.readouterr().out
    paid = swarm.parse(["--out", "x", "--spend", "--limit", "1", "--hours", "1", *few])
    assert paid.spend and swarm.arms(paid.lead, paid.worker, no_review=True)[1].kwargs["review"] is False
    for wrong in (["--spend"], ["--spend", "--limit", "5", "--hours", "1"], ["--spend", "--scripted"]):
        with pytest.raises(SystemExit):
            swarm.parse(["--out", "x", *wrong])


def test_a_price_is_said_as_other_lists_say_it():
    model = prices.model("deepseek-v4.1-flash-1214")
    said_there = model.pricing()
    assert float(said_there["prompt"]) * 1e6 == pytest.approx(model.input)
    assert float(said_there["input_cache_read"]) * 1e6 == pytest.approx(model.cached_input)
    assert json.dumps(said_there).count("e-") == 0
