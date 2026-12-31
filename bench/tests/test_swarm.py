"""The comparison of a swarm: its terms, its words, and the script that plays its agents."""

from __future__ import annotations

import dataclasses
import json

import pytest

from blinkcode_bench import prices, prove, script, swarm, swarm_seconds, swarm_tasks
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
    text = swarm.table(found, swarm.arms("a", "b"), {"swarm": 2}, 32)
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
        assert "A swarm is NOT worth it" in swarm.table(found, swarm.arms("a", "b"), {}, 32)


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
    crowd, blind, worker, lead = swarm.arms("strong", "cheap")
    assert blind.kwargs == {**crowd.kwargs, "look": False}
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
        files = [path for part in plan["tasks"] for path in part["files"]]
        assert len(set(names)) == len(parts) >= 5 and len(set(files)) == len(files), task.name
        if swarm_tasks.is_large(task):
            continue
        assert len(files) == 2 * len(parts), task.name
        late = [part for part in plan["tasks"] if part["after"]]
        assert [part["name"] for part in late] == {"notebook": ["commands"], "charts": ["chart"]}.get(
            task.name, []
        )
        assert all(set(part["after"]) == set(names) - {part["name"]} for part in late)


def test_a_large_job_has_many_parts_and_the_order_they_need():
    by_name = {task.name: swarm.parts_of(task) for task in TASKS if swarm_tasks.is_large(task)}
    assert sorted(by_name) == ["desk-workspaces", "untested-package", "untyped-house"]
    for name, count in (("untested-package", 24), ("untyped-house", 72)):
        assert len(by_name[name]) == count and not any(part.after for part in by_name[name])
    desk = {part.name: part for part in by_name["desk-workspaces"]}
    assert len(desk) == 22 and sorted(desk["shared"].files) == [
        "desk/access.py",
        "desk/audit.py",
        "desk/schema.py",
    ]
    assert "tickets" in desk["comments"].after and "companies" in desk["contracts"].after
    assert len(desk["api"].after) == 21


def test_the_seconds_of_a_swarm_are_told_apart():
    def step(at, name, **more):
        return {"type": "swarm", "at": at * 1000, "step": name, **more}

    plan = {
        "tasks": [{"name": "a"}, {"name": "b"}, {"name": "c", "after": ["a"]}],
        "estimate": {"swarm_seconds": 90.0, "alone_seconds": 70.0, "swarm_usd": 2, "alone_usd": 1},
    }
    lines = [
        step(100, "planning"),
        step(120, "proposed", plan=plan),
        step(120, "started", plan=plan),
        step(121, "task_started", task="a"),
        step(131, "task_checking", task="a"),
        step(132, "task_returned", task="a"),
        step(133, "task_started", task="a"),
        step(138, "task_checking", task="a"),
        step(139, "task_landed", task="a"),
        step(141, "task_started", task="b"),
        step(144, "task_started", task="c"),
        step(171, "task_checking", task="b"),
        step(172, "task_landed", task="b"),
        step(174, "task_checking", task="c"),
        step(175, "task_landed", task="c"),
        step(176, "reviewing"),
        step(196, "reviewed"),
        step(197, "task_started", task="repairs"),
        step(206, "finished"),
    ]
    found = swarm_seconds.seconds(lines)
    assert (found.plan, found.parts, found.look, found.repairs) == (20, 56, 20, 10)
    assert (found.longest, found.longest_name, found.writing) == (30, "b", 75)
    # `a` waited 1 second, `b` 21 for a place, and `c` 5 after `a` had landed.
    assert (found.waiting, found.landing, found.sent_back, found.said) == (27, 4, 1, (90, 70))
    assert "longest part 30 (b)" in str(found)
    without = [line for line in lines if line["step"] != "reviewing"]
    assert swarm_seconds.seconds(without).look == 0 and swarm_seconds.seconds(lines[:-1]) is None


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
    first, second, last = (script.play(scenes, asked(words, "Bash", "Land", results=n)) for n in range(3))
    assert "money/loans.py" in first.answer.call.arguments["command"]
    assert second.answer.call.name == "Land" and last.answer.call is None and last.answer.text == "Done."
    review = f"There is only this one look\n{job}\n## loans"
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
    assert "9 trials" in told and "Nothing was run" in told and not (tmp_path / "run").exists()
    swarm.main(["--out", str(tmp_path / "run"), "--small"])
    assert "90 trials" in capsys.readouterr().out
    few = ["--arms", "swarm", "one-worker", "--tasks", "money", "charts", "caches", "--repeats", "1"]
    swarm.main(["--out", str(tmp_path / "run"), *few])
    assert "6 trials" in capsys.readouterr().out
    paid = swarm.parse(["--out", "x", "--spend", "--limit", "1", "--hours", "1", *few])
    alone = swarm.arms(paid.lead, paid.worker, no_review=True)[2]
    assert paid.spend and alone.kwargs["settings"] == {"review": {"when": "never"}}
    for wrong in (["--spend"], ["--spend", "--limit", "5", "--hours", "1"], ["--spend", "--scripted"]):
        with pytest.raises(SystemExit):
            swarm.parse(["--out", "x", *wrong])


def test_a_price_is_said_as_other_lists_say_it():
    model = prices.model("deepseek-v4.1-flash-1214")
    said_there = model.pricing()
    assert float(said_there["prompt"]) * 1e6 == pytest.approx(model.input)
    assert float(said_there["input_cache_read"]) * 1e6 == pytest.approx(model.cached_input)
    assert json.dumps(said_there).count("e-") == 0
