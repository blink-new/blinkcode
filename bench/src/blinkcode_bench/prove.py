"""Real Harbor runs that cost nothing: harnesses, containers and graders are real, the model is a script.

    uv run --group harbor python -m blinkcode_bench.prove --arms claude-code pi --out /tmp/proof

The script gives the task's own reference solution to the shell of each harness, which must earn the full
reward, or a command that does nothing, which must earn none. So a pass shows that the whole way works, from
the prompt to the grade, and says nothing about how good a harness is.
"""

from __future__ import annotations

import argparse
import asyncio
import dataclasses
import json
import sys
from pathlib import Path
from typing import Any

from . import harbor_job, prices, sets, trials
from .model_server import ModelServer
from .prices import Model
from .proxy import Proxy
from .script import Scene
from .wire import Format

#: Small tasks of the development set whose graders don't measure time: a busy machine must not fail them.
TASKS = ("cancel-async-tasks", "sanitize-git-repo")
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


async def fetch(task: sets.Task, folder: Path) -> Path:
    """The task's files, by the hash that was written down. They stay out of this repository."""
    process = await asyncio.create_subprocess_exec(
        harbor_job.harbor(), "download", task.package, "--output-dir", str(folder), "--overwrite",
        env=harbor_job.clean_environment(folder / "home", ""),
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT,
    )  # fmt: skip
    output, _ = await process.communicate()
    found = folder / task.name
    if process.returncode or not (found / "instruction.md").exists():
        raise RuntimeError(f"{task.package} could not be fetched: {output.decode(errors='replace')[-800:]}")
    return found


def scene(task: Path, solve: bool) -> Scene:
    """Recognised by the first words of the task."""
    words = (task / "instruction.md").read_text().strip().splitlines()[0][:60]
    if not solve:
        return Scene(when=words, commands=("true",), say="Done.")
    solution = (task / "solution" / "solve.sh").read_text()
    write = f"cat > /tmp/solve.sh <<'END-OF-SOLUTION'\n{solution}\nEND-OF-SOLUTION\nbash /tmp/solve.sh"
    return Scene(when=words, commands=(write,), say="Done.")


async def prove(arms: list[harbor_job.Arm], names: list[str], out: Path, solve: bool) -> list[dict[str, Any]]:
    listed = {task.name: task for task in sets.tasks("development")}
    chosen = [listed[name] for name in names]
    folders = await asyncio.gather(*(fetch(task, out / "tasks") for task in chosen))
    server = ModelServer([scene(folder, solve) for folder in folders], out / "model.jsonl")
    await server.start()
    model = scripted(prices.model(MODEL), server.port)
    proxy = Proxy(model, "high", "no-key", limit=5.0, log=out / "calls.jsonl")
    await proxy.start(DOCKER_HOST)
    bench = trials.Bench(
        folder=out,
        proxy=proxy,
        address=f"http://{DOCKER_HOST}:{proxy.port}",
        model=MODEL,
        effort="high",
        trial_limit=1.0,
    )
    try:
        await bench.run(trials.plan(arms, chosen, 1), at_once=4, hours=0.5)
    finally:
        await proxy.stop()
        await server.stop()
    return [line for ended in bench.ledger.ended.values() for line in ended]


def main() -> None:
    known = harbor_job.arms()
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--arms", nargs="+", choices=sorted(known), default=sorted(known))
    parser.add_argument("--tasks", nargs="+", default=list(TASKS))
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--do-nothing", action="store_true", help="the script doesn't solve the tasks")
    options = parser.parse_args()
    harbor_job.harbor()
    wanted = "failed" if options.do_nothing else "solved"
    chosen = [known[key] for key in options.arms]
    found = asyncio.run(prove(chosen, options.tasks, options.out.resolve(), not options.do_nothing))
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
    good = [line for line in found if line["outcome"] == wanted]
    if len(good) != len(chosen) * len(options.tasks):
        sys.exit(f"{len(good)} of {len(chosen) * len(options.tasks)} trials were {wanted}")


if __name__ == "__main__":
    main()
