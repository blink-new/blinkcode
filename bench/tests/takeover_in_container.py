"""Runs inside the container of another program: it stops there halfway, and Blink Code opens it by its ID.

Both are started in a pseudo-terminal as an ordinary user, by the code that the speed test uses.
"""

from __future__ import annotations

import contextlib
import hashlib
import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

FOLDER = Path(sys.argv[1])
sys.path.insert(0, str(FOLDER))
import probe  # noqa: E402

HOME, WORK = Path("/home/agent"), Path("/work")
#: Where the other programs keep their sessions.
THEIRS = (".claude/projects", ".codex/sessions", ".local/share/opencode")


def pictures() -> dict[str, list[object]]:
    """Every session file of the other program: its bytes and its time."""
    files = [file for name in THEIRS for file in sorted((HOME / name).rglob("*")) if file.is_file()]
    # SQLite's own shared memory changes with every reader, and holds nothing.
    return {
        str(file): [hashlib.sha256(file.read_bytes()).hexdigest(), file.stat().st_mtime_ns]
        for file in files
        if not file.name.endswith("-shm")
    }


def wait_for(terminal: probe.Terminal, choices: tuple[str, ...], limit: float) -> None:
    """Until one of these was written. Colors and moves between the words are passed over. A letter that stood
    in its cell before is not written again, so there is more than one to go by."""
    wanted = [words.replace(" ", "").encode() for words in choices]
    until = time.monotonic() + limit
    while time.monotonic() < until:
        written = b"".join(data for _, data in list(terminal.output))
        plain = probe.ESCAPES.sub(b"", written).replace(b" ", b"")
        if any(words in plain for words in wanted):
            return
        time.sleep(0.05)
    raise probe.Failed(f"none of {choices} came")


def keep_screen(name: str, terminal: probe.Terminal, result: dict) -> None:
    with (FOLDER / f"{name}.bin").open("wb") as raw:
        result[f"{name}_pieces"] = [(at, raw.write(data)) for at, data in list(terminal.output)]


def stop_halfway(job: dict, result: dict) -> None:
    opened: dict = {}
    terminal = probe._open(job, opened)
    try:
        time.sleep(1)
        probe._ask(job, terminal, opened)
        until = time.monotonic() + 60
        while not (state := probe.server_turns(job["server"])) or not state[-1]["last"]:
            if time.monotonic() > until:
                raise probe.Failed("it never got halfway")
            time.sleep(0.5)
            if not state:
                terminal.send(b"\r")
        # What the server said last still has to reach its files.
        time.sleep(5)
    finally:
        keep_screen("theirs", terminal, result)
    with contextlib.suppress(ProcessLookupError):
        os.killpg(terminal.pid, signal.SIGKILL)
    time.sleep(1)


def listed(job: dict) -> str | None:
    """The ID of the other program's session, as our shell lists it."""
    command = [job["ours"][0], "sessions", "list", "--from", job["from"], "--json"]
    done = subprocess.run(
        command, env=job["ours_env"], cwd=WORK, user=job["uid"], capture_output=True, text=True, check=True
    )
    sessions = json.loads(done.stdout)["sessions"]
    return sessions[0]["id"] if sessions else None


def go_on(job: dict, result: dict) -> None:
    result["began_at"] = time.monotonic()
    # One without a word about being open counts as busy for a minute.
    until = time.monotonic() + 75
    while not (found := listed(job)):
        if time.monotonic() > until:
            raise probe.Failed("it isn't listed")
        time.sleep(1)
    terminal = probe.Terminal([*job["ours"], "--resume", found], job["ours_env"], str(WORK), job["uid"])
    try:
        wait_for(terminal, ("Nothing was sent",), 30)
        time.sleep(1.5)
        result["entered_at"] = time.monotonic()
        terminal.send(job["goes_on"].encode())
        time.sleep(0.5)
        terminal.send(b"\r")
        # Not by the words: our screen writes only the cells that differ, so one of their letters can be
        # missing in what is written. The server knows when it gave its last answer.
        until = time.monotonic() + 60
        while not any(
            turn["scene"] == job["goes_on"] and turn["last"] and turn["answered_at"]
            for turn in probe.server_turns(job["server"])
        ):
            if time.monotonic() > until:
                raise probe.Failed("it never asked for its last answer")
            time.sleep(0.1)
        time.sleep(2)
    finally:
        keep_screen("ours", terminal, result)


def main() -> None:
    job = json.loads((FOLDER / "job.json").read_text())
    for name, text in job["files"].items():
        (WORK / name).write_text(text)
        os.chown(WORK / name, job["uid"], job["uid"])
    result: dict = {}
    try:
        stop_halfway(job, result)
        before = pictures()
        result["their_files"] = len(before)
        go_on(job, result)
        now = pictures()
        result["changed"] = [name for name in {**before, **now} if before.get(name) != now.get(name)]
        test = subprocess.run(
            ["python3", "test_prices.py"], cwd=WORK, capture_output=True, text=True, check=False
        )
        result["test"] = test.stdout.strip() or test.stderr.strip()[-500:]
    except probe.Failed as error:
        result["failed"] = str(error)
    (FOLDER / "result.json").write_text(json.dumps(result))
    os.kill(-1, signal.SIGKILL)


if __name__ == "__main__":
    main()
