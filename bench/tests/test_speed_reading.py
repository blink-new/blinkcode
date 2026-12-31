"""How a run becomes numbers, and when it must not."""

from __future__ import annotations

import re

from blinkcode_bench.speed import run
from blinkcode_bench.speed.screen import Replay, shows


def replay(*pieces: bytes) -> Replay:
    return Replay(b"".join(pieces), [(index, len(piece)) for index, piece in enumerate(pieces)])


def test_a_word_is_seen_when_its_last_letter_is_drawn():
    recorded = replay(b"\x1b[2J\x1b[H", b"\x1b[5;1HDO", b"\x1b[5;4HE", b"\x1b[5;3HN", b"\x1b[2J")
    assert recorded.until(shows("DONE")) == 3
    assert "DONE" in recorded.screen_at(3)
    assert recorded.screen_at() == ""


def test_each_heading_is_seen_once_at_its_first_moment():
    recorded = replay(b"Step 1\r\n", b"Step 2\r\n", b"\x1b[2J\x1b[HStep 2 Step 3")
    assert recorded.first_seen(re.compile(r"Step (\d+)")) == {"1": 0, "2": 1, "3": 2}


def test_sequences_that_draw_nothing_leave_no_text():
    recorded = replay(
        b"\x1b[>1u\x1b[?2026$p\x1b[2 q\x1b[>4;2m", b"\x1bP+q544e\x1b\\", b"a\x1b[4:3mb", b"\x1b[", b"0mc"
    )
    assert recorded.screen_at() == "abc"


def test_a_failed_run_gives_a_reason_and_no_number():
    program = run.Program(key="x", label="X", version="1.0", argv=[])
    assert run.read("session", {"failed": "it crashed"}, program) == {"problem": "it crashed"}
    wrong = run.read("version", {"version_text": "x 2.0", "version_ms": [1.0]}, program)
    assert "expected version 1.0" in wrong["problem"]


def test_the_summary_shows_the_spread_and_how_many_runs_counted():
    samples = [{"a": 1.0}, {"a": 5.0}, {"a": 2.0}, {"problem": "crashed"}]
    assert run.summary(samples) == {"a": {"median": 2.0, "low": 1.0, "high": 5.0, "runs": 3}}


def a_session(results):
    """One session as the probe and the server leave it, with these outputs of the 24 commands."""
    asked = [{"role": "user", "content": "read all notes"}]
    answered = [*asked, *({"role": "tool", "content": text} for text in results)]
    memory = {"pss_mb": 10.0, "rss_mb": 11.0, "processes": [{"name": "x"}]}

    def record(at, messages):
        body = {"model": "m", "messages": messages}
        return {"scene": "read all notes", "format": "chat", "at": at, "answered_at": at + 1, "body": body}

    return {
        "screen": replay(b"NOTES-READ"), "asked_at": 0, "first_output_ms": 1.0, "prompt_takes_key_ms": 2.0,
        "memory_after_start": memory, "memory_after_calls": memory, "idle_cpu_percent": 0.0, "idle_bytes": 0,
        "idle_seconds": 15.0, "requests": [record(0.0, asked), record(1.5, answered)],
    }  # fmt: skip


def test_a_program_that_runs_no_commands_keeps_its_start_and_gets_no_number_for_the_work(monkeypatch):
    monkeypatch.setattr(run.tokens, "count", len)
    program = run.Program(key="x", label="X", argv=[])
    refused = run.read("session", a_session(["Commands are not allowed."] * 24), program)
    assert refused["prompt_takes_key_ms"] == 2.0 and refused["memory_after_start_mb"] == 10.0
    assert "memory_after_calls_mb" not in refused and "step_ms" not in refused
    assert "0 of 24 commands" in refused["problem"] and "Commands are not allowed." in refused["problem"]
    done = run.read("session", a_session([f"note {n:02d} line 80" for n in range(1, 25)]), program)
    assert "problem" not in done and done["step_ms"] == 500.0


def test_a_region_that_moves_takes_its_lines_along():
    """Our own screen moves what stands above the prompt, and writes only the cells that differ after it."""
    raw = b"one\r\ntwo\r\nthree\r\nprompt\x1b[1;3r\x1b[2S\x1b[r\x1b[2;1Hfour"
    assert Replay(raw, [(1, len(raw))]).screen_at() == "three\nfour\n\nprompt"
    back = b"\x1b[1;3r\x1b[1T\x1b[r"
    assert Replay(raw + back, [(1, len(raw + back))]).screen_at() == "three\nfour\nprompt"
