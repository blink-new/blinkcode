"""The probe against a program whose numbers are known. Needs Docker, and says so when it is missing."""

from __future__ import annotations

import asyncio
import subprocess
import sys
from pathlib import Path

import pytest

from blinkcode_bench.model_server import ModelServer
from blinkcode_bench.speed import probe, run

IMAGE = "blinkcode-speed/known"


@pytest.fixture(scope="module")
def measured():
    """One real run of each kind, all through the code that measures real programs."""
    folder = Path(__file__).with_name("known")
    run.docker("build", "-q", "-t", IMAGE, str(folder))
    known = run.Program(
        key="known",
        label="Known",
        version="1.0",
        argv=["python3", "/opt/agent/program.py"],
        env={"KNOWN_URL": "{url}"},
    )

    async def main():
        address = run.gateway()
        server = ModelServer(run.SCENES)
        await server.start(address)
        bench = run.Bench(server, f"http://{address}:{server.port}", idle=6, version_runs=3)
        try:
            results = {kind: await bench.measure(known, kind) for kind in run.READERS}
            numbers = {kind: run.read(kind, result, known) for kind, result in results.items()}
            return {**numbers, "seen": results["session"]["screen"].screen_at()}
        finally:
            await server.stop()

    return asyncio.run(main())


def test_start_is_when_the_prompt_takes_a_key_and_not_the_first_output(measured):
    session = measured["session"]
    assert "problem" not in session, session
    # It writes a line, sleeps for 400 ms, and only then listens. An unanswered question would add seconds.
    assert 400 <= session["prompt_takes_key_ms"] - session["first_output_ms"] < 900


def test_memory_counts_a_helper_that_left_the_family(measured):
    assert len(measured["session"]["processes"]) == 2
    assert 100 < measured["session"]["memory_after_start_mb"] < 135


def test_idle_cpu_and_output_are_what_the_program_does(measured):
    assert 15 < measured["session"]["idle_cpu_percent"] < 26
    assert 11_000 < measured["session"]["idle_bytes_per_minute"] < 12_600


def test_an_enter_that_a_starting_program_swallows_is_pressed_again_and_the_time_goes_on(measured):
    """The letters are typed about 0.8 s after the prompt shows; the program listens to Enter after 1.5 s."""
    empty = measured["empty"]
    assert "problem" not in empty, empty
    assert empty["enters"] in (2, 3)
    assert 500 < empty["first_request_after_ms"] < 1600


def test_version_is_timed_to_its_end(measured):
    assert 200 < measured["version"]["version_ms"] < 400


def test_the_stream_is_measured_while_it_runs(measured):
    stream = measured["stream"]
    assert "problem" not in stream, stream
    assert stream["stream_cpu_percent"] > measured["session"]["idle_cpu_percent"]


def test_the_program_can_neither_read_the_probe_nor_gain_power(measured):
    """The known program tries, and shows a word if it gets anywhere."""
    assert "POWER" not in measured["seen"]


def test_the_probe_refuses_to_run_outside_a_container(tmp_path):
    done = subprocess.run(
        [sys.executable, probe.__file__, str(tmp_path)], capture_output=True, text=True, check=False
    )
    assert done.returncode != 0
    assert "only in a container" in done.stderr


def test_a_question_cut_in_two_is_answered_once():
    """TUI-279 seen from the terminal's side: one answer for each question, however the bytes arrive."""
    answers = []
    terminal = object.__new__(probe.Terminal)
    terminal.send = answers.append
    tail = b""
    for piece in (b"hello \x1b", b"[c and \x1b]11;", b"?\x07 more", b" text"):
        tail = terminal.answer(tail, piece)
    assert answers == [b"\x1b[?62;22c", b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\"]
