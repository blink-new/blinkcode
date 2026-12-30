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
