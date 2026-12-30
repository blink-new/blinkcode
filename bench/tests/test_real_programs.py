"""The real releases, started for real. Needs Docker, npm and Rust, so the proof workflow runs it:

uv run pytest -m real
"""

from __future__ import annotations

import asyncio
import dataclasses

import pytest

from blinkcode_bench import report
from blinkcode_bench.model_server import ModelServer
from blinkcode_bench.speed import run


@pytest.fixture(scope="module")
def measured():
    """One short round over every program, through the code that makes the published table."""
    programs = [
        dataclasses.replace(program, version=run.source_version()) if program.from_source else program
        for program in run.programs().values()
    ]
    for program in programs:
        run.build(program)

    async def main():
        address = run.gateway()
        server = ModelServer(run.SCENES)
        await server.start(address)
        bench = run.Bench(server, f"http://{address}:{server.port}", idle=1, version_runs=1)
        try:
            return {
                program.key: {
                    kind: run.read(kind, await bench.measure(program, kind), program)
                    for kind in ("version", "empty", "session")
                }
                for program in programs
            }
        finally:
            await server.stop()

    return asyncio.run(main())


@pytest.mark.real
def test_every_real_program_is_measured_the_same_way(measured):
    """F-0667: its real release starts, takes a key, and shows its version, memory and download size."""
    assert {"blinkcode", "claude-code", "codex", "opencode", "pi"} <= set(measured)
    for name, found in measured.items():
        # A wrong version gives a problem and no time.
        assert found["version"].get("version_ms", 0) > 0, (name, found["version"])
        assert 0 < found["session"]["prompt_takes_key_ms"] < 20_000, name
        assert found["session"]["memory_after_start_mb"] > 1, name
    for program in run.programs().values():
        assert program.from_source or run.download_bytes(program) > 1_000_000, program.key


@pytest.mark.real
def test_the_first_request_of_every_program_is_counted_in_both_folders(measured):
    """F-0668: what each program sends before the first prompt, in an empty and in a normal project."""
    for name, found in measured.items():
        empty = found["empty"]["tokens_in_an_empty_folder"]
        normal = found["session"]["tokens_before_first_word"]
        assert 100 < empty < 100_000 and 100 < normal < 100_000, (name, empty, normal)


def test_the_published_table_names_every_version_and_the_machine():
    """F-0667: a number without its version and machine can't be checked by anybody."""
    text = report.DOCUMENT.read_text()
    for program in run.programs().values():
        assert program.from_source or f"{program.label}<br>{program.version}" in text
    assert "**Machine:**" in text and "Every run: [`bench/results/speed/" in text
