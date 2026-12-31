"""The free proof through Harbor: what the script says to whom."""

from __future__ import annotations

import json

from blinkcode_bench import prove
from blinkcode_bench.script import Scene, play
from blinkcode_bench.sets import FILE
from blinkcode_bench.wire import Item, Request, ToolSpec

ENGINE = FILE.parents[2] / "crates" / "engine" / "src"
TASK = Scene(when="Sanitize my repository", commands=("bash /tmp/solve.sh",))


def asked(words, *results):
    items = [Item("user", words), *(Item("tool_result", result) for result in results)]
    shell = ToolSpec("Bash", {"properties": {"command": {"type": "string"}}, "required": ["command"]})
    return Request("chat", "m", True, tuple(items), (shell,), [], None, None)


def test_the_reviewer_is_not_told_to_solve_the_task():
    scenes = [prove.REVIEW, TASK]
    assert play(scenes, asked("Sanitize my repository of keys.")).answer.call.name == "Bash"
    prompt = (
        f"<task>\nSanitize my repository of keys.\n</task>\n\n<change>\n-a\n</change>\n\n{prove.REVIEW.when}"
    )
    review = play(scenes, asked(prompt)).answer
    assert review.call is None and review.text.endswith("VERDICT: ok")


def test_the_review_is_known_by_the_words_the_engine_uses():
    """If they change there, the proof would send the reviewer to work again."""
    engine = (ENGINE / "review.rs").read_text()
    assert any(phrase in engine for phrase in (prove.REVIEW.when, prove.REVIEW_NEW.when))
    assert f'"{prove.REVIEW.say.splitlines()[-1]}"' in engine


def test_the_script_answers_fresh_and_own_look_prompts():
    for prompt, scene in ((prove.REVIEW_NEW.when, prove.REVIEW_NEW), (prove.OWN_LOOK.when, prove.OWN_LOOK)):
        assert play([scene], asked(prompt)).answer.text == scene.say


def test_a_request_the_script_has_no_answer_to_is_named(tmp_path):
    calls = [{"status": 200}, {"status": 400, "error": "no shell"}, {"status": 400, "error": "no shell"}]
    (tmp_path / "model.jsonl").write_text("".join(json.dumps(call) + "\n" for call in calls))
    assert prove.unscripted(tmp_path) == ["no shell"]
