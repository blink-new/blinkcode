"""Claude Code, Codex and OpenCode, their real releases, stop halfway. Blink Code opens what they left.

uv run pytest -m real
"""

from __future__ import annotations

import asyncio
import json
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

import pytest
from aiohttp import web

from blinkcode_bench import model_server, script, wire
from blinkcode_bench.speed import run
from blinkcode_bench.speed.screen import Replay

TASK = "The function total in prices.py is wrong: discount is a percentage. Make test_prices.py pass."
GOES_ON = "Go on with this task and finish it"
LAST_WORDS = "TAKEN-OVER-AND-DONE"
FILES = {
    "prices.py": "def total(prices, discount):\n    return sum(prices) - discount\n",
    "test_prices.py": "from prices import total\n\nassert total([10, 20], 10) == 27\nprint('ok')\n",
}
RIGHT = "def total(prices, discount):\n    return sum(prices) * (100 - discount) / 100\n"


def play(_, request: wire.Request) -> script.Turn:
    """The other program looks at the code and runs the test. Ours reads the file and mends it."""
    if not request.tools:
        return script.Turn(wire.Answer(text="Fix the prices"), None)
    began = [at for at, item in enumerate(request.items) if item.kind == "user" and GOES_ON in item.text]
    since = request.items[began[-1] :] if began else request.items
    done = sum(item.kind == "tool_result" for item in since)
    path = f"{run.PROJECT}/prices.py"
    if began:
        calls = [
            lambda tools: wire.ToolCall("Read", {"file_path": path}),
            lambda tools: script.write_call(tools, path, RIGHT),
        ]
    else:
        calls = [
            lambda tools: script.shell_call(tools, "cat prices.py"),
            lambda tools: script.shell_call(tools, "python3 test_prices.py"),
        ]
    if began and not any(tool.name == "Write" for tool in request.tools):
        # The agent that looks at the change afterwards has only tools that read.
        return script.Turn(wire.Answer(text="Nothing to repair.\nVERDICT: ok"), None)
    call = calls[done](request.tools) if done < len(calls) else None
    words = "" if call else LAST_WORDS
    answer = wire.Answer(text=words, call=call, input_tokens=9000, output_tokens=30)
    return script.Turn(answer, script.Scene(when=GOES_ON if began else TASK))


class UsageLimit(model_server.ModelServer):
    """Refuses the other program once it has seen the test fail, as an account at its limit does."""

    async def _handle(self, request: web.Request) -> web.StreamResponse:
        form = wire.format_of(request.path) if request.method == "POST" else None
        if form and not request.path.endswith("/count_tokens"):
            asked = wire.read(form, json.loads(await request.read()))
            words = " ".join(item.text for item in asked.items if item.kind == "user")
            results = sum(item.kind == "tool_result" for item in asked.items)
            if asked.tools and TASK in words and GOES_ON not in words and results >= 2:
                now = time.monotonic()
                self.records.append({"at": now, "scene": TASK, "last": True, "answered_at": now})
                return self._refusal(form)
        return await super()._handle(request)

    @staticmethod
    def _refusal(form: str) -> web.Response:
        reset = int(time.time()) + 7200
        error = {
            "type": "usage_limit_reached" if form == "responses" else "rate_limit_error",
            "message": "The usage limit has been reached",
            "resets_at": reset,
        }
        headers = {
            "anthropic-ratelimit-unified-status": "rejected",
            "anthropic-ratelimit-unified-reset": str(reset),
            "retry-after": "7200",
            "x-should-retry": "false",
        }
        return web.json_response({"type": "error", "error": error}, status=429, headers=headers)


def job_of(program: run.Program, ours: run.Program, url: str) -> tuple[dict, dict]:
    def fill(text: str) -> str:
        return text.replace("{url}", url).replace("{model}", run.MODEL).replace("{folder}", run.PROJECT)

    common = {
        "HOME": "/home/agent", "USER": "agent", "SHELL": "/bin/bash", "LANG": "C.UTF-8",
        "TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/local/bin:/usr/bin:/bin",
    }  # fmt: skip
    job = {
        "argv": [fill(word) for word in [*program.argv, *program.args]],
        "env": {**common, **{name: fill(value) for name, value in program.env.items()}},
        "ours": ["/opt/blinkcode", *(fill(word) for word in ours.args)],
        "ours_env": {**common, **ours.env},
        "cwd": run.PROJECT, "uid": 4242, "server": url, "prompt": TASK, "start_limit": 30,
        "files": FILES, "goes_on": GOES_ON, "from": program.key,
    }  # fmt: skip
    files = {name: fill(text) for name, text in {**ours.files, **program.files}.items()}
    if settings := files.get(".claude/settings.json"):
        # Without a mode of its own it asks at the first prompt whether to use its automatic one.
        rules = json.loads(settings)["permissions"]
        files[".claude/settings.json"] = json.dumps({"permissions": {**rules, "defaultMode": "acceptEdits"}})
    return job, files


async def taken_over(program: run.Program, ours: run.Program) -> tuple[dict, list[dict]]:
    address = run.gateway()
    server = UsageLimit(())
    await server.start(address)
    folder = Path(tempfile.mkdtemp(prefix="blinkcode-takeover-"))
    try:
        job, files = job_of(program, ours, f"http://{address}:{server.port}")
        (folder / "job.json").write_text(json.dumps(job))
        shutil.copy(run.PROBE, folder / "probe.py")
        shutil.copy(Path(__file__).with_name("takeover_in_container.py"), folder / "run.py")
        for name, text in files.items():
            (folder / "home" / name).parent.mkdir(parents=True, exist_ok=True)
            (folder / "home" / name).write_text(text)
        start = "cp -r /bench/home/. /home/agent/ && chown -R agent:agent /home/agent && chmod 700 /bench"
        process = await asyncio.create_subprocess_exec(
            "docker", "run", "--rm", "--network", run.NETWORK, "--memory", "8g", "--pids-limit", "1024",
            "--security-opt", "no-new-privileges", "-v", f"{folder}:/bench",
            "-v", f"{run.HARNESSES / 'blinkcode' / 'blinkcode'}:/opt/blinkcode:ro",
            program.image, "sh", "-c", f"{start} && exec python3 /bench/run.py /bench",
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT,
        )  # fmt: skip
        output, _ = await asyncio.wait_for(process.communicate(), timeout=240)
        assert (folder / "result.json").exists(), output.decode(errors="replace")[-2000:]
        result = json.loads((folder / "result.json").read_text())
        for name in ("theirs", "ours"):
            if pieces := result.pop(f"{name}_pieces", None):
                result[name] = Replay((folder / f"{name}.bin").read_bytes(), pieces)
        return result, server.records
    finally:
        # The files in it can belong to the user of the container.
        subprocess.run(
            ["docker", "run", "--rm", "-v", f"{folder}:/bench", program.image, "sh", "-c", "rm -rf /bench/*"],
            check=False,
        )
        shutil.rmtree(folder, ignore_errors=True)
        await server.stop()


def what_happened(result: dict, records: list[dict]) -> str:
    """Both screens as they stood at the end, and every request with its last items."""
    lines = [str(result.get("failed", result.get("test")))]
    for who in ("theirs", "ours"):
        if who in result:
            lines += [f"---- {who}", result[who].screen_at()]
    for record in records:
        since = record["at"] - result.get("began_at", record["at"])
        answered = record.get("answered_at")
        took = f"{answered - record['at']:.2f} s" if answered else "no answer"
        body = record.get("body") or {}
        items = body.get("messages") or body.get("input") or []
        last = json.dumps(items[-2:])[-1500:]
        asked = f"{since:8.2f} s  {record.get('path')}  {record.get('scene')!r}"
        lines += [f"{asked}  {took}  {record.get('error', '')}", f"    {last}"]
    return "\n".join(lines)


@pytest.mark.real
@pytest.mark.parametrize("name", ["claude-code", "codex", "opencode"])
def test_a_job_that_another_program_left_is_finished(name, monkeypatch):
    """F-0519, F-0520: files that its real release wrote. It opens by its ID, nothing is sent before the
    first prompt, and none of its files changed."""
    monkeypatch.setattr(model_server, "play", play)
    programs = run.programs()
    program, ours = programs[name], programs["blinkcode"]
    run.build(ours)
    run.build(program)
    result, records = asyncio.run(taken_over(program, ours))
    if "failed" in result or result["test"] != "ok":
        # An assertion would cut both screens short.
        pytest.fail(what_happened(result, records), pytrace=False)
    assert LAST_WORDS in result["ours"].screen_at(), what_happened(result, records)
    assert result["their_files"] > 0 and result["changed"] == []

    asked = [
        record for record in records if record.get("method") == "POST" and record["at"] > result["began_at"]
    ]
    assert asked and all(record["at"] >= result["entered_at"] for record in asked), "sent before the prompt"
    first = json.dumps(asked[0]["body"])
    assert TASK in first and "python3 test_prices.py" in first, first[:2000]
    opened = result["ours"].screen_at(int(result["entered_at"] * 1e9))
    assert f"From {program.label.removesuffix(' CLI')}" in opened and "Nothing was sent" in opened, opened
