"""The words and tables about solved tasks, made from made-up books of runs."""

from __future__ import annotations

import dataclasses
import json

from test_analysis import ARMS, LABELS, made_up

from blinkcode_bench import report, solved

#: Runs of one design on several models have different prices.
PRICES = {
    f"m{number}": {"input": number / 10, "cached_input": 0.003, "output": 1.2} for number in range(1, 5)
}


def a_run(folder, name, design, rows, which="held_out"):
    run = folder / name
    run.mkdir(parents=True)
    described = {
        "set": which,
        "commit": "c0ffee",
        "model": design.models[0],
        "prices": PRICES[design.models[0]],
        "effort": "high",
        "repeats": design.repeats,
        "arms": {
            arm: {"label": LABELS[arm], "version": "1.0", "unattended": f"`--{arm}-yolo`"} for arm in ARMS
        },
        "tasks": [
            {"benchmark": benchmark, "name": task, "ref": "sha256:0"} for benchmark, task in design.tasks
        ],
    }
    (run / "run.json").write_text(json.dumps(described))
    lines = [
        {"event": "ended", "at": 1798650000.0, "key": f"{row['arm']}|{row['task']}|{row['repeat']}", **row}
        for row in rows
    ]
    (run / "trials.jsonl").write_text("".join(json.dumps(line) + "\n" for line in lines))
    return run


def test_without_a_run_it_says_so(tmp_path):
    assert "Not measured yet" in solved.document(tmp_path)


def test_a_run_shows_every_count_and_only_allowed_words(tmp_path):
    design, rows = made_up(
        21, gains={"blinkcode": 0.2}, crash={"opencode": 0.1}, provider={"claude-code": 0.1}, models=("m1",)
    )
    a_run(tmp_path, "final", design, rows)
    text = solved.document(tmp_path)
    assert "Held-out tasks" in text and "144 tasks, 5 tries" in text
    header = next(line for line in text.splitlines() if "harness failed" in line).split(" | ")
    claude = next(line for line in text.splitlines() if line.startswith("| Claude Code 1.0 | **")).split(
        " | "
    )
    opencode = next(line for line in text.splitlines() if line.startswith("| OpenCode 1.0 | **")).split(" | ")
    assert int(claude[header.index("provider failed")]) > 50
    assert int(opencode[header.index("harness failed")]) > 50
    assert opencode[header.index("provider failed")] == "0"
    assert "The task's container is the only sandbox." in text and "OpenCode 1.0: `--opencode-yolo`" in text
    assert "Blink Code 1.0 solves more tasks than Claude Code 1.0 (" in text
    assert "with m1 on 144 tasks we did not tune on (2026-12-30)" in text


def test_every_number_names_its_commit_model_prices_and_logs(tmp_path):
    """F-0666: what somebody needs to repeat a number, or to check it, stands beside it."""
    design, rows = made_up(28, repeats=1, models=("m1", "m2"))
    for model in design.models:
        alone = dataclasses.replace(design, models=(model,))
        a_run(tmp_path, f"final-{model}", alone, [row for row in rows if row["model"] == model])
    text = solved.document(tmp_path)
    assert "m1 at effort high and m2 at effort high" in text
    assert "m1 $0.1 in, $0.003 from the cache, $1.2 out; m2 $0.2 in" in text
    for model in design.models:
        folder = f"../bench/results/runs/final-{model}"
        assert f"({folder}/trials.jsonl), [settings]({folder}/run.json), made with commit `c0ffee`." in text


def test_an_unfinished_run_shows_no_number(tmp_path):
    design, rows = made_up(22, repeats=1, models=("m1",))
    a_run(tmp_path, "cut", design, rows[:-3])
    text = solved.document(tmp_path)
    assert "Not finished" in text and "3 planned trials" in text and "%" not in text


def test_development_results_make_no_claim(tmp_path):
    design, rows = made_up(23, gains={"blinkcode": 0.2}, repeats=2, models=("m1",))
    a_run(tmp_path, "dev", design, rows, which="development")
    text = solved.document(tmp_path)
    assert "used for tuning" in text and "solves more" not in text


def test_the_newest_run_of_each_set_is_shown(tmp_path):
    design, rows = made_up(24, repeats=1, models=("m1",))
    # The one that ended last, whatever its name: "dev-9" comes after "dev-10" in the alphabet.
    for name, which, hour in (
        ("dev-10", "development", 2),
        ("dev-9", "development", 1),
        ("final", "held_out", 0),
    ):
        timed = [{**row, "at": 1798650000.0 + 3600 * hour} for row in rows]
        a_run(tmp_path, name, design, timed, which)
    assert [[f.name for f in folders] for folders in solved.newest(tmp_path)] == [["final"], ["dev-10"]]


def test_runs_of_one_design_on_several_models_are_one_result(tmp_path):
    design, rows = made_up(25, gains={"blinkcode": 0.2}, repeats=2)
    for model in design.models:
        alone = dataclasses.replace(design, models=(model,))
        a_run(tmp_path, f"final-{model}", alone, [row for row in rows if row["model"] == model])
    # Another number of tries is another design, and isn't mixed in.
    other, more = made_up(26, repeats=1, models=("m4",))
    a_run(tmp_path, "a-first-try", other, more)
    assert [[f.name for f in folders] for folders in solved.newest(tmp_path)] == [
        ["final-m1", "final-m2", "final-m3"]
    ]
    text = solved.document(tmp_path)
    assert "with m1 and m2 and m3 on 144 tasks" in text
    assert "| Solved, by model | m1 | m2 | m3 |" in text


def test_the_rivals_can_be_shown_before_blink_code_is_measured(tmp_path):
    design, rows = made_up(27, repeats=1, models=("m1",))
    rivals = dataclasses.replace(design, arms=("claude-code", "opencode"))
    run = a_run(tmp_path, "rivals", rivals, [row for row in rows if row["arm"] != "blinkcode"])
    described = json.loads((run / "run.json").read_text())
    del described["arms"]["blinkcode"]
    (run / "run.json").write_text(json.dumps(described))
    text = solved.document(tmp_path)
    assert "Blink Code isn't part of this run." in text and "| Claude Code 1.0 | **" in text
    assert "What this shows" not in text


def test_a_published_run_names_no_folder_of_the_machine(tmp_path, monkeypatch):
    monkeypatch.setenv("HOME", "/home/somebody")
    run = tmp_path / "runs" / "one"
    run.mkdir(parents=True)
    (run / "run.json").write_text("{}")
    (run / "trials.jsonl").write_text(f'{{"message": "no {run}/jobs/x and /home/somebody/.cache"}}\n')
    added = solved.add(run, tmp_path / "results")
    assert (added / "trials.jsonl").read_text() == '{"message": "no ~/jobs/x and ~/.cache"}\n'


def test_the_real_document_says_that_nothing_is_measured_yet():
    if not list((report.RESULTS / "runs").glob("*/run.json")):
        assert "**Not measured yet.** No paid run has been made." in report.document()
