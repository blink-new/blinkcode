"""Runs inside the container, beside the measured program and never in it.

It opens a pseudo-terminal, starts the program there as an ordinary user, types like a person, and
reads time, memory and CPU from the kernel. Everything in the container that isn't this process
belongs to the measured program, so helpers it leaves behind are counted too.

Only the standard library: the container holds nothing that was put there for measuring but this file.
"""

from __future__ import annotations

import contextlib
import fcntl
import json
import os
import pty
import re
import signal
import struct
import subprocess
import sys
import termios
import threading
import time
import urllib.request
from pathlib import Path

ROWS, COLUMNS = 40, 120
#: The letter typed to see whether the prompt is alive.
KEY = b"Z"
KEY_EVERY = 0.01
TICK = os.sysconf("SC_CLK_TCK")

ESCAPES = re.compile(
    rb"\x1b\[[0-?]*[ -/]*[@-~]"  # CSI
    rb"|\x1b[\]PX^_].*?(?:\x07|\x1b\\)"  # OSC, DCS, SOS, PM, APC
    rb"|\x1b[ -/]*[0-~]",
    re.DOTALL,
)

#: Questions a program asks its terminal, with the answers of a plain xterm. A program that gets none
#: waits for a timeout, which would be our fault and not its own.
QUESTIONS = [
    (re.compile(rb"\x1b\[0?c"), lambda m: b"\x1b[?62;22c"),
    (re.compile(rb"\x1b\[>0?c"), lambda m: b"\x1b[>41;390;0c"),
    (re.compile(rb"\x1b\[5n"), lambda m: b"\x1b[0n"),
    (re.compile(rb"\x1b\[6n"), lambda m: b"\x1b[1;1R"),
    (re.compile(rb"\x1b\[\?6n"), lambda m: b"\x1b[?1;1R"),
    (re.compile(rb"\x1b\[>0?q"), lambda m: b"\x1bP>|XTerm(390)\x1b\\"),
    (re.compile(rb"\x1b\[14t"), lambda m: b"\x1b[4;%d;%dt" % (ROWS * 20, COLUMNS * 10)),
    (re.compile(rb"\x1b\[16t"), lambda m: b"\x1b[6;20;10t"),
    (re.compile(rb"\x1b\[18t"), lambda m: b"\x1b[8;%d;%dt" % (ROWS, COLUMNS)),
    (re.compile(rb"\x1b\]10;\?(?:\x07|\x1b\\)"), lambda m: b"\x1b]10;rgb:e6e6/e6e6/e6e6\x1b\\"),
    (re.compile(rb"\x1b\]11;\?(?:\x07|\x1b\\)"), lambda m: b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\"),
    (re.compile(rb"\x1b\]12;\?(?:\x07|\x1b\\)"), lambda m: b"\x1b]12;rgb:e6e6/e6e6/e6e6\x1b\\"),
    (
        re.compile(rb"\x1b\]4;(\d+);\?(?:\x07|\x1b\\)"),
        lambda m: b"\x1b]4;%s;rgb:8080/8080/8080\x1b\\" % m[1],
    ),
    (
        re.compile(rb"\x1b\[\?(\d+)\$p"),
        lambda m: b"\x1b[?%s;%d$y" % (m[1], 2 if m[1] in (b"1004", b"2004", b"2026") else 0),
    ),
]
LONGEST_QUESTION = 32
#: Seconds without a request after which Enter is pressed again.
ENTER_AGAIN = 0.5


class Failed(Exception):
    """The program did not do what this measurement needs. The cell stays empty and says why."""


class Terminal:
    """The program in its pseudo-terminal. A thread notes when each piece of output arrives."""

    def __init__(self, argv: list[str], env: dict[str, str], cwd: str, uid: int):
        self.output: list[tuple[int, bytes]] = []
        self.key_seen_at: int | None = None
        self._looking = False
        self._look_tail = b""
        self.master, slave = pty.openpty()
        fcntl.ioctl(self.master, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        clock, child_clock = os.pipe()
        self.pid = os.fork()
        if self.pid == 0:
            self._become(argv, env, cwd, uid, slave, child_clock)
        os.close(slave)
        os.close(child_clock)
        self.started_at = int.from_bytes(os.read(clock, 8), "little")
        os.close(clock)
        threading.Thread(target=self._read, daemon=True).start()

    @staticmethod
    def _become(argv: list[str], env: dict[str, str], cwd: str, uid: int, slave: int, clock: int) -> None:
        try:
            os.setsid()
            fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
            for fd in range(3):
                os.dup2(slave, fd)
            os.setgroups([])
            os.setgid(uid)
            os.setuid(uid)
            os.chdir(cwd)
            os.closerange(3, clock)
            os.set_inheritable(clock, False)
            os.write(clock, time.monotonic_ns().to_bytes(8, "little"))
            os.execvpe(argv[0], argv, env)
        except BaseException as error:
            os.write(2, f"could not start {argv[0]}: {error}\n".encode())
        finally:
            os._exit(127)

    def _read(self) -> None:
        tail = b""
        while True:
            try:
                data = os.read(self.master, 1 << 20)
            except OSError:
                return
            if not data:
                return
            now = time.monotonic_ns()
            self.output.append((now, data))
            tail = self.answer(tail, data)
            if self._looking and self.key_seen_at is None:
                self._look_tail += data
                if KEY in ESCAPES.sub(b"", self._look_tail):
                    self.key_seen_at = now

    def answer(self, tail: bytes, data: bytes) -> bytes:
        """Answers the questions that end in `data`; `tail` is the end of what came before it."""
        seen = tail + data
        for question, answer in QUESTIONS:
            for match in question.finditer(seen):
                if match.end() > len(tail):
                    self.send(answer(match))
        return seen[-LONGEST_QUESTION:]

    def send(self, data: bytes) -> None:
        with contextlib.suppress(OSError):
            os.write(self.master, data)

    def _kernel_echoes(self) -> bool:
        return bool(termios.tcgetattr(self.master)[3] & termios.ECHO)

    def wait_for_prompt(self, limit: float) -> int:
        """Types a letter every 10 ms until one is on the screen. Returns how many were typed.

        Before the program takes over the keyboard the kernel would echo the letter itself, so
        typing starts when that echo is off.
        """
        until = time.monotonic() + limit
        while self._kernel_echoes():
            self._check(until, "never took over the keyboard")
            time.sleep(0.0005)
        self._looking = True
        typed = 0
        while self.key_seen_at is None:
            self._check(until, "showed no typed letter")
            self.send(KEY)
            typed += 1
            time.sleep(KEY_EVERY)
        return typed

    def _check(self, until: float, what: str) -> None:
        if not alive(self.pid):
            raise Failed("the program ended during start")
        if time.monotonic() > until:
            raise Failed(f"the program {what} in time")

    def type(self, text: str) -> None:
        # Slow enough not to be taken for a paste.
        for letter in text:
            self.send(letter.encode())
            time.sleep(0.02)

    def bytes_between(self, start: int, end: int) -> int:
        return sum(len(data) for at, data in self.output if start <= at < end)


_reaped_cpu = 0.0
_ended: set[int] = set()


def _reap() -> None:
    """This process is the first in the container, so orphans come to it."""
    global _reaped_cpu
    with contextlib.suppress(ChildProcessError):
        while True:
            pid, _, usage = os.wait4(-1, os.WNOHANG)
            if pid == 0:
                return
            _ended.add(pid)
            _reaped_cpu += usage.ru_utime + usage.ru_stime


def alive(pid: int) -> bool:
    _reap()
    return pid not in _ended


def _processes() -> list[int]:
    return [int(entry) for entry in os.listdir("/proc") if entry.isdigit() and int(entry) != os.getpid()]


def cpu_seconds() -> float:
    """CPU used so far by every process of the program, ended ones included."""
    _reap()
    total = _reaped_cpu
    for pid in _processes():
        with contextlib.suppress(OSError):
            fields = Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()
            # The kernel's own clock of that process, in nanoseconds; children it waited for in ticks.
            own = time.clock_gettime_ns((~pid << 3) | 2) / 1e9
            total += own + (int(fields[13]) + int(fields[14])) / TICK
    return total


def memory() -> dict[str, object]:
    """Memory of the whole process tree. Shared pages are split between those that share them."""
    parts = []
    for pid in _processes():
        try:
            rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
            name = Path(f"/proc/{pid}/comm").read_text().strip()
        except (FileNotFoundError, ProcessLookupError):
            continue
        sizes = dict(re.findall(r"^(\w+):\s+(\d+) kB", rollup, re.MULTILINE))
        if sizes:
            parts.append(
                {
                    "name": name,
                    "pss_kb": int(sizes["Pss"]),
                    "rss_kb": int(sizes["Rss"]),
                    "anonymous_kb": int(sizes["Anonymous"]),
                }
            )
    return {
        "processes": parts,
        **{
            f"{kind}_mb": sum(part[f"{kind}_kb"] for part in parts) / 1024
            for kind in ("pss", "rss", "anonymous")
        },
    }


def server_turns(url: str) -> list[dict[str, object]]:
    with urllib.request.urlopen(f"{url}/_bench/state", timeout=5) as reply:
        return json.load(reply)["turns"]


def wait_for_turn(job: dict, terminal: Terminal, limit: float, ready: str) -> dict[str, object]:
    """Waits until the model server has begun (`streaming`) or finished (`answered_at`) the last turn."""
    until = time.monotonic() + limit
    asked = time.monotonic() + 15
    while time.monotonic() < until:
        turns = server_turns(job["server"])
        for turn in turns:
            if turn["last"] and turn[ready]:
                return turn
        if not turns and time.monotonic() > asked:
            raise Failed("the prompt was typed, but no request with it reached the model")
        if not alive(terminal.pid):
            raise Failed("the program ended before the model was done")
        time.sleep(0.02)
    raise Failed("the model never got to its last turn in time")


def _open(job: dict, result: dict) -> Terminal:
    terminal = Terminal(job["argv"], job["env"], job["cwd"], job["uid"])
    result["terminal"] = terminal
    typed = terminal.wait_for_prompt(job["start_limit"])
    result["started_at"] = terminal.started_at
    result["first_output_ms"] = (terminal.output[0][0] - terminal.started_at) / 1e6
    result["prompt_takes_key_ms"] = (terminal.key_seen_at - terminal.started_at) / 1e6
    result["keys_typed"] = typed
    time.sleep(0.2)
    for _ in range(typed):
        terminal.send(b"\x7f")
        time.sleep(0.01)
    result["erased_at"] = time.monotonic_ns()
    return terminal


def _ask(job: dict, terminal: Terminal, result: dict) -> None:
    terminal.type(job["prompt"])
    time.sleep(0.5)
    result["entered_at"] = time.monotonic_ns()
    terminal.send(b"\r")


def session(job: dict, result: dict) -> None:
    """Start, memory, a quiet window, then the scripted tool calls and memory again."""
    terminal = _open(job, result)
    time.sleep(job["settle"])
    result["memory_after_start"] = memory()
    begin, cpu = time.monotonic_ns(), cpu_seconds()
    time.sleep(job["idle"])
    end, cpu_end = time.monotonic_ns(), cpu_seconds()
    result["idle_seconds"] = (end - begin) / 1e9
    result["idle_cpu_percent"] = (cpu_end - cpu) / result["idle_seconds"] * 100
    result["idle_bytes"] = terminal.bytes_between(begin, end)
    result["asked_at"] = time.monotonic_ns()
    _ask(job, terminal, result)
    wait_for_turn(job, terminal, job["work_limit"], "answered_at")
    time.sleep(2)
    result["memory_after_calls"] = memory()


def stream(job: dict, result: dict) -> None:
    """CPU while an answer streams in at a steady rate."""
    terminal = _open(job, result)
    time.sleep(job["settle"])
    result["asked_at"] = time.monotonic_ns()
    _ask(job, terminal, result)
    wait_for_turn(job, terminal, 60, "streaming")
    time.sleep(1)
    begin, cpu = time.monotonic_ns(), cpu_seconds()
    time.sleep(job["stream_window"])
    end, cpu_end = time.monotonic_ns(), cpu_seconds()
    result["stream_seconds"] = (end - begin) / 1e9
    result["stream_cpu_percent"] = (cpu_end - cpu) / result["stream_seconds"] * 100
    result["stream_bytes"] = terminal.bytes_between(begin, end)
    result["window_ended_at"] = end
    result["last_turn"] = wait_for_turn(job, terminal, job["work_limit"], "answered_at")
    time.sleep(2)


def ask(job: dict, result: dict) -> None:
    """One question right after start, for the server to record what comes with it.

    A program that shows letters before it is ready can swallow the Enter. A person sees the words still
    standing there and presses it again, so this does too, and the time runs from the first one.
    """
    terminal = _open(job, result)
    result["asked_at"] = time.monotonic_ns()
    _ask(job, terminal, result)
    result["enters"] = 1
    while not _heard(job, ENTER_AGAIN) and result["enters"] * ENTER_AGAIN < 15:
        terminal.send(b"\r")
        result["enters"] += 1
    wait_for_turn(job, terminal, 60, "answered_at")


def _heard(job: dict, limit: float) -> bool:
    until = time.monotonic() + limit
    while time.monotonic() < until:
        if server_turns(job["server"]):
            return True
        time.sleep(0.02)
    return False


def version(job: dict, result: dict) -> None:
    """`--version`, from start to exit, several times. The first run only fills the disk cache."""
    times = []
    for _ in range(job["version_runs"] + 1):
        begin = time.monotonic_ns()
        done = subprocess.run(
            job["argv"], env=job["env"], cwd=job["cwd"], user=job["uid"], group=job["uid"], extra_groups=[],
            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60, check=False,
        )  # fmt: skip
        times.append((time.monotonic_ns() - begin) / 1e6)
        if done.returncode != 0:
            raise Failed(f"--version ended with {done.returncode}: {done.stderr[-500:]}")
    result["version_text"] = done.stdout.strip()
    result["version_ms"] = times[1:]


def main() -> None:
    if os.getpid() != 1:
        sys.exit(
            "The probe counts, and at the end kills, every process it can see: run it only in a container."
        )
    folder = Path(sys.argv[1])
    job = json.loads((folder / "job.json").read_text())
    sys.setswitchinterval(0.0005)
    result: dict = {}
    try:
        {"session": session, "stream": stream, "ask": ask, "version": version}[job["kind"]](job, result)
    except Failed as error:
        result["failed"] = str(error)
    terminal = result.pop("terminal", None)
    if terminal:
        with (folder / "screen.bin").open("wb") as raw:
            pieces = [(at, raw.write(data)) for at, data in list(terminal.output)]
        result["output"] = pieces
    (folder / "result.json").write_text(json.dumps(result))
    os.kill(-1, signal.SIGKILL)


if __name__ == "__main__":
    main()
