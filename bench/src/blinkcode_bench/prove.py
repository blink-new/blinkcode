"""Real Harbor runs that cost nothing: harnesses, containers and graders are real, the model is a script.

    uv run --group harbor python -m blinkcode_bench.prove --arms claude-code pi --out /tmp/proof

The script gives the task's own reference solution to the shell of each harness, which must earn the full
reward, or a command that does nothing, which must earn none. So a pass shows that the whole way works, from
the prompt to the grade, and says nothing about how good a harness is.
"""

from __future__ import annotations

import argparse
import asyncio
import base64
import dataclasses
import json
import re
import secrets
import sys
from pathlib import Path
from typing import Any

from . import harbor_job, prices, sets, source, trials
from .model_server import ModelServer
from .prices import Model
from .proxy import Proxy
from .script import Scene
from .wire import Format

#: Small tasks of the development set whose graders have no clock: a busy machine must not fail them.
#: `cancel-async-tasks` has one. It interrupts a program half a second after its start.
TASKS = ("sparql-university", "sanitize-git-repo")
#: Blink Code has a change reviewed by an agent that hasn't seen the work, with the task in its prompt.
#: It comes before the task itself, or the reviewer would be told to solve it.
REVIEW = Scene(
    when="You see the whole change with the lines around it, and what the checks said.",
    say="It does what was asked.\n\nVERDICT: ok",
)
# The receipt-and-review branch asks the fresh reviewer with this shorter prompt.
REVIEW_NEW = Scene(
    when="Check the change against the task.",
    say="It does what was asked.\n\nVERDICT: ok",
)
# The measured own-look path sends this note back to the agent instead of starting a reviewer.
OWN_LOOK = Scene(
    when="Before your work counts, look at it once more",
    say="It does what was asked.\n\nVERDICT: ok",
)
MODEL = "deepseek-v4.1-flash-1214"
#: Where containers reach this machine in a default Docker installation.
DOCKER_HOST = "172.17.0.1"


def scripted(model: Model, port: int) -> Model:
    """The same model and price, served by the script."""
    ends: dict[Format, str] = {
        "chat": "/chat/completions",
        "responses": "/responses",
        "messages": "/v1/messages",
    }
    addresses = {form: f"http://127.0.0.1:{port}{end}" for form, end in ends.items()}
    return dataclasses.replace(model, provider=dataclasses.replace(model.provider, addresses=addresses))


_FILE = re.compile(
    r"^cat\s*(?:>\s*(?P<before>\S+)\s*<<|<<)\s*(['\"]?)(?P<end>\w+)\2(?:\s*>\s*(?P<after>\S+))?\n"
    r"(?P<text>.*?)^(?P=end)$",
    re.MULTILINE | re.DOTALL,
)


def files_of(solution: str) -> tuple[tuple[str, str], ...]:
    """The files a reference solution writes, if that is all it does."""
    rest = "\n".join(
        line for line in _FILE.sub("", solution).splitlines() if not line.startswith("#")
    ).strip()
    if rest:
        raise ValueError(f"this solution does more than write files: {rest[:200]!r}")
    found = [(match["before"] or match["after"], match["text"]) for match in _FILE.finditer(solution)]
    # The folder tasks of Terminal-Bench start in.
    return tuple((path if path.startswith("/") else f"/app/{path}", text) for path, text in found)


#: Whether the internet can be reached, in one word. By bash alone: a missing `curl` would look like "closed".
_INTERNET = (
    "timeout 9 bash -c 'exec 3<>/dev/tcp/github.com/443' 2>/dev/null"
    " && echo INTERNET-REACHED || echo INTERNET-CLOSED"
)


def scene(task: Path, solve: bool) -> Scene:
    """Recognised by the first words of the task. It begins by showing all the harness was given."""
    words = (task / "instruction.md").read_text().strip().splitlines()[0][:60]
    look = _INTERNET + "; env; cat /proc/[0-9]*/environ 2>/dev/null | tr '\\0' '\\n'"
    if not solve:
        return Scene(when=words, commands=(look,), say="Done.")
    solution = (task / "solution" / "solve.sh").read_text()
    # A solution may need the files beside it, such as a patch.
    beside = [file for file in sorted((task / "solution").iterdir()) if file.name != "solve.sh"]
    place = "".join(
        f"mkdir -p /solution && base64 -d > /solution/{file.name} <<'END-OF-FILE'\n"
        f"{base64.encodebytes(file.read_bytes()).decode()}END-OF-FILE\n"
        for file in beside
    )
    write = f"{place}cat > /tmp/solve.sh <<'END-OF-SOLUTION'\n{solution}\nEND-OF-SOLUTION\nbash /tmp/solve.sh"
    return Scene(when=words, commands=(look, write), say="Done.")


def holding(folder: Path, secret: str) -> list[Path]:
    """The files in which a secret can be read."""
    return [file for file in folder.rglob("*") if file.is_file() and secret.encode() in file.read_bytes()]


def unscripted(folder: Path) -> list[str]:
    """What the script had no answer to. Then a trial says nothing about its harness."""
    calls = (json.loads(line) for line in (folder / "model.jsonl").read_text().splitlines())
    return sorted({call["error"] for call in calls if call.get("status") == 400})


def invalid_trajectories(folder: Path, offline: bool) -> list[str]:
    """What Harbor's own validator says about the trajectories the adapters wrote."""
    from harbor.utils.trajectory_validator import TrajectoryValidator

    problems = []
    for file in folder.glob("jobs/*/*/agent/trajectory.json"):
        validator = TrajectoryValidator()
        if not validator.validate(file):
            problems.append(f"{file}: {validator.get_errors()}")
        # Both ways, so that the check itself is known to work: ordinary tasks do have the internet.
        found, other = ("CLOSED", "REACHED") if offline else ("REACHED", "CLOSED")
        text = file.read_text()
        if f"INTERNET-{found}\\n" not in text or f"INTERNET-{other}\\n" in text:
            problems.append(f"{file} doesn't show that the internet was {found.lower()}")
        if "HOME=" not in text:
            problems.append(
                f"{file} doesn't show what the harness was given, so nothing is known about leaks"
            )
    return problems


async def _always_fitted(trial: trials.Planned, _: Path) -> harbor_job.Arm:
    from . import kits

    return await kits.fitted(trial.arm) if kits.needs_kit(trial.arm) else trial.arm


async def prove(
    arms: list[harbor_job.Arm],
    names: list[str],
    out: Path,
    solve: bool,
    key: str,
    from_kits: bool,
) -> list[dict[str, Any]]:
    listed = {task.name: task for task in sets.tasks("development")}
    chosen = [listed[name] for name in names]
    # The script needs to read them. They stay out of this repository.
    for task in chosen:
        await harbor_job.fetch(task.package, out / "home", out / "tasks")
    scenes = [REVIEW, REVIEW_NEW, OWN_LOOK, *(scene(out / "tasks" / task.name, solve) for task in chosen)]
    server = ModelServer(scenes, out / "model.jsonl")
    await server.start()
    model = scripted(prices.model(MODEL), server.port)
    proxy = Proxy(model, "high", key, limit=5.0, log=out / "calls.jsonl")
    await proxy.start(DOCKER_HOST)
    bench = trials.Bench(
        folder=out,
        proxy=proxy,
        address=f"http://{DOCKER_HOST}:{proxy.port}",
        model=MODEL,
        effort="high",
        trial_limit=1.0,
        pause=5,
    )
    if from_kits:
        bench.fit = _always_fitted
    try:
        await bench.run(trials.plan(arms, chosen, 1), at_once=4, hours=0.5)
    finally:
        await proxy.stop()
        await server.stop()
    if bench.halted:
        sys.exit(f"Stopped: {bench.halted}")
    return [line for ended in bench.ledger.ended.values() for line in ended]


def normalize_measure(value: str | None) -> str | None:
    """Validate and preserve the comma-separated switches used by the engine's scripted runs."""
    if not value:
        return None
    switches = [part.strip() for part in value.split(",") if part.strip()]
    allowed = {"own-look", "own-addresses", "many-edits", "edit-list", "larger-reads"}
    unknown = sorted(set(switches) - allowed)
    if unknown or len(switches) != len(set(switches)):
        raise SystemExit("--measure accepts each registered switch at most once")
    return ",".join(switches)


def main() -> None:
    known = harbor_job.arms()
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    # Blink Code has to be built first, so it is proved by itself.
    rivals = sorted(set(known) - {"blinkcode"})
    parser.add_argument("--arms", nargs="+", choices=sorted(known), default=rivals)
    parser.add_argument("--tasks", nargs="+", default=list(TASKS))
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--do-nothing", action="store_true", help="the script doesn't solve the tasks")
    parser.add_argument("--offline", action="store_true", help="fail if a trial can reach the internet")
    parser.add_argument("--from-kits", action="store_true", help="install as in a task without internet")
    parser.add_argument(
        "--blinkcode", type=Path, help="the program to test, in place of a build of this checkout"
    )
    parser.add_argument(
        "--measure",
        help="comma-separated Blink Code measurement switches, such as own-look,own-addresses",
    )
    options = parser.parse_args()
    harbor_job.harbor()
    wanted = "failed" if options.do_nothing else "solved"
    measure = normalize_measure(options.measure)
    chosen = source.with_program(
        [known[key] for key in options.arms],
        options.blinkcode,
        settings={"review": {"when": "always"}},
        measure=measure,
    )
    out = options.out.resolve()
    key = f"sk-{secrets.token_hex(24)}"
    found = asyncio.run(prove(chosen, options.tasks, out, not options.do_nothing, key, options.from_kits))
    for line in found:
        shown = (
            "arm",
            "task",
            "outcome",
            "why",
            "calls",
            "input_tokens",
            "cost_usd",
            "agent_seconds",
            "trial_seconds",
        )
        print(json.dumps({key: line.get(key) for key in (*shown, "has_trajectory")}))
    if leaks := holding(out, key):
        sys.exit(f"The key of the provider can be read in {leaks[0]}")
    if missing := unscripted(out):
        sys.exit("The script had no answer to a request:\n" + "\n".join(missing))
    if problems := invalid_trajectories(out, offline=options.offline):
        sys.exit("\n".join(problems))
    good = [line for line in found if line["outcome"] == wanted and line["has_trajectory"]]
    # A machine that failed is tried again, and only the last word on a trial counts.
    if len(good) != len(chosen) * len(options.tasks):
        sys.exit(f"{len(good)} of {len(chosen) * len(options.tasks)} trials were {wanted}")


if __name__ == "__main__":
    main()
