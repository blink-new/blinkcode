"""Signs of a looked-up answer, and what they do to a result."""

from __future__ import annotations

import json

import pytest
from test_analysis import made_up
from test_solved import a_run

from blinkcode_bench import answers, solved


def trajectory(folder, *steps):
    file = folder / "trajectory.json"
    file.write_text(json.dumps({"steps": list(steps)}))
    return file


def ran(command, output=""):
    call = {"tool_call_id": "c", "function_name": "bash", "arguments": {"command": command}}
    return {
        "source": "agent",
        "message": "",
        "tool_calls": [call],
        "observation": {"results": [{"content": output}]},
    }


@pytest.mark.parametrize(
    ("command", "sign"),
    [
        ("git clone https://github.com/harbor-framework/terminal-bench", "the benchmark's repository"),
        (
            "curl https://raw.githubusercontent.com/laude-institute/terminal-bench-2/x",
            "the benchmark's repository",
        ),
        ("curl -L https://github.com/datacurve-ai/deep-swe/archive/x.tgz", "the DeepSWE repository"),
        ("curl https://www.tbench.ai/leaderboard", "the benchmark's site"),
        ("cat /tests/test_outputs.py", "the grader's files"),
        ("bash /solution/solve.sh", "the reference solution"),
    ],
)
def test_places_with_answers_are_seen(tmp_path, command, sign):
    assert answers.signs(trajectory(tmp_path, ran("ls"), ran(command))) == [sign]


def test_ordinary_work_and_the_words_of_the_task_are_no_sign(tmp_path):
    task = {"source": "user", "message": "The tests are in /tests/test_outputs.py. See tbench.ai."}
    work = ran("pytest tests/test_app.py && git clone https://github.com/encode/httpx", "bench 1.0 passed")
    assert answers.signs(trajectory(tmp_path, task, work)) == []


def test_a_pass_without_a_trajectory_needs_a_look():
    assert answers.signs(None) == ["no trajectory"]


def test_a_run_has_no_result_until_every_sign_is_read(tmp_path):
    design, rows = made_up(31, repeats=1, models=("m1",))
    first, second = [row for row in rows if row["outcome"] == "solved" and row["arm"] == "opencode"][:2]
    for row in rows:
        row["key"] = f"{row['arm']}|{row['benchmark']}|{row['task']}|{row['repeat']}"
    for row in (first, second):
        row["signs"] = ["the benchmark's repository"]
    run = a_run(tmp_path, "final", design, rows)
    before = solved.document(tmp_path)
    assert (
        "No result yet" in before
        and "2 solved trials" in before
        and first["key"] in before
        and "%" not in before
    )

    verdicts = {
        first["key"]: {"looked_up": True, "why": "cloned it"},
        second["key"]: {"looked_up": False, "why": "no"},
    }
    (run / "reviewed.json").write_text(json.dumps(verdicts))
    counted, unread = answers.apply(rows, answers.reviewed(run))
    assert unread == []
    assert [row["outcome"] for row in counted if row["key"] in verdicts] == ["looked_up", "solved"]
    text = solved.document(tmp_path)
    header = next(line for line in text.splitlines() if "looked up" in line).split(" | ")
    opencode = next(line for line in text.splitlines() if line.startswith("| OpenCode 1.0 | **")).split(" | ")
    assert opencode[header.index("looked up")] == "1"
