"""Our Harbor agent: what it makes of the lines a real run of Blink Code printed."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

import pytest

pytest.importorskip("harbor", reason="needs the group `harbor`")

from harbor.models.trajectories import Trajectory

from blinkcode_bench.blinkcode_agent import read_lines, to_trajectory, with_lead

#: `blinkcode -p --output-format stream-json` with the scripted model, in an empty container.
RECORDED = (Path(__file__).parent / "recorded" / "blinkcode-run.jsonl").read_text()


def test_a_recorded_run_becomes_a_valid_trajectory():
    made = to_trajectory(read_lines(RECORDED), "m")
    again = Trajectory.model_validate(made.to_json_dict())
    assert [step.source for step in again.steps] == ["user", "agent", "agent"]
    writing, last = again.steps[1:]
    assert writing.tool_calls[0].function_name == "Write"
    assert writing.observation.results[0].source_call_id == writing.tool_calls[0].tool_call_id
    assert last.message == "Done."
    # Each count stands at the message its call made, and the sum is that of the run's last line.
    assert [step.metrics.completion_tokens for step in (writing, last)] == [30, 1]
    result = json.loads(RECORDED.splitlines()[-1])
    assert again.final_metrics.total_prompt_tokens == result["usage"]["input_tokens"]
    assert again.final_metrics.total_completion_tokens == result["usage"]["output_tokens"]
    assert again.extra["result"]["exit_code"] == 0


def test_a_run_that_was_killed_keeps_what_it_did():
    cut = RECORDED[: RECORDED.index('"tool_finished"') + 5]
    made = to_trajectory(read_lines(cut), "m")
    assert [step.source for step in made.steps] == ["user", "agent"]
    assert made.extra is None
    assert to_trajectory(read_lines(""), "m") is None


def event(kind, agent=None, **more):
    return {"type": kind, "at": 1, "seq": 1, **({"agent_id": agent} if agent else {}), **more}


def said(text, role="assistant", **more):
    return {"message": {"role": role, "parts": [{"type": "text", "text": text}]}, **more}


def used(tokens, usd=None):
    usage = {"input": tokens, "output": 1, "cache_read": 0, "cache_write": 0, "reasoning": 0}
    return {"model": "m", "usage": usage, **({"cost": {"usd": usd, "reported": True}} if usd else {})}


def test_subagents_and_side_calls_are_in_the_sum():
    lines = [
        event("message_added", **said("go", "user")),
        event("usage_updated", **used(100, 0.1)),
        event("message_added", **said("I ask a helper.")),
        event("usage_updated", agent="a1", **used(7, 0.2)),
        event("message_added", agent="a1", **said("Helped.")),
        # A summary of the conversation: a call without a message.
        event("usage_updated", **used(1000, 0.4)),
        event("usage_updated", **used(20, 0.8)),
        event("message_added", **said("Done.")),
    ]
    made = to_trajectory(lines, "m")
    assert [step.metrics.prompt_tokens for step in made.steps if step.metrics] == [100, 20]
    assert made.final_metrics.total_prompt_tokens == 1127
    assert made.final_metrics.total_cost_usd == pytest.approx(1.5)
    [helper] = made.subagent_trajectories
    assert helper.trajectory_id == "a1" and helper.final_metrics.total_prompt_tokens == 7


def test_arguments_that_are_no_json_are_kept():
    call = {"type": "tool_call", "id": "c", "name": "Read", "arguments": "{broken"}
    made = to_trajectory([event("message_added", message={"role": "assistant", "parts": [call]})], "m")
    assert made.steps[0].tool_calls[0].arguments == {"as_written": "{broken"}


def swarm_agent(tmp_path):
    from blinkcode_bench.blinkcode_agent import BlinkCodeSwarm

    program = tmp_path / "blinkcode"
    program.write_bytes(b"x")
    return BlinkCodeSwarm(
        logs_dir=tmp_path, model_name="deepseek/strong", binary=str(program), sha256="0", worker="cheap",
        effort="high", context_window=5, base_url="http://proxy/v1",
    )  # fmt: skip


def test_a_swarm_is_started_with_both_models_and_ends_with_its_own_exit_code(tmp_path, monkeypatch):
    agent = swarm_agent(tmp_path)
    monkeypatch.setattr(type(agent), "settings", lambda self: {"models": {"it's": {}}})
    folder = tmp_path / "bin"
    folder.mkdir()
    program = folder / "blinkcode"
    # It says how it was called, leaves a session behind, and fails.
    program.write_text(
        '#!/bin/sh\nprintf "%s\\n" "$@"\nmkdir -p "$HOME/.local/share/blinkcode/sessions/p"\n'
        'echo \'{"type":"swarm"}\' > "$HOME/.local/share/blinkcode/sessions/p/s.jsonl"\nexit 6\n'
    )
    program.chmod(0o755)
    monkeypatch.setattr(agent, "environment_logs_dir", tmp_path, raising=False)
    task = tmp_path / "task.txt"
    task.write_text('--do it\nand "that" $HOME')
    home = tmp_path / "home"
    home.mkdir()
    environment = {"PATH": f"{folder}:/usr/bin:/bin", "HOME": str(home)}
    done = subprocess.run(["bash", "-c", agent.command(str(task))], env=environment, check=False)
    assert done.returncode == 6, "what comes after it changes nothing about how it ended"
    called = (tmp_path / "swarm.json").read_text()
    assert called.startswith("swarm\n--yes\n--anyway\n--json\n--apply\n--permission-mode\nbypass\n")
    assert "--model\nbench:strong\n--worker-model\nbench:cheap\n" in called
    assert called.endswith('--\n--do it\nand "that" $HOME\n')
    assert json.loads((home / ".config/blinkcode/settings.json").read_text()) == {"models": {"it's": {}}}
    assert (tmp_path / "blinkcode.jsonl").read_text() == '{"type":"swarm"}\n'


def test_the_lead_of_a_swarm_stands_first_and_everybody_is_in_the_sum():
    lines = [
        {**event("swarm", step="planning", id="s1", job="j"), "agent": "a1"},
        event("message_added", agent="a1", **said("You split", "user")),
        event("usage_updated", agent="a1", **used(100, 0.5)),
        event("message_added", agent="a1", **said("A plan.")),
        event("message_added", agent="a2", **said("Your part", "user")),
        event("usage_updated", agent="a2", **used(7, 0.25)),
        event("message_added", agent="a2", **said("Done.")),
    ]
    # As the first line of a session's file.
    head = {"blinkcode_session": 1, "id": "s", "cwd": "/app"}
    made = to_trajectory(with_lead([head, *lines]), "strong")
    assert [step.message for step in made.steps] == ["You split", "A plan."]
    assert [helper.trajectory_id for helper in made.subagent_trajectories] == ["a2"]
    assert made.final_metrics.total_cost_usd == pytest.approx(0.75)
    assert with_lead(lines[1:]) == lines[1:], "without a lead nothing is moved"
