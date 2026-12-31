"""Is a swarm worth it? The same jobs by a swarm, by one agent with the workers' model, and by the lead's
model alone. All three are Blink Code, in the same containers, with the same effort for the same model.
The jobs are the large ones: the program itself leaves small ones to one agent.

    uv run --group harbor python -m blinkcode_bench.swarm --lead <model> --worker <model> --repeats 3 \\
        --out results/runs/swarm-1
    ... --limit 60 --hours 4 --spend     # the same with these three is the run itself
    ... --scripted                       # real containers and graders with the scripted model; no cost

What has to hold for a swarm to be worth it was written down before any run, in TERMS. The jobs are ours and
public, which is said beside every number.
"""

from __future__ import annotations

import argparse
import asyncio
import dataclasses
import json
import os
import re
import secrets
import sys
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Literal

from . import harbor_job, prices, prove, source, swarm_tasks, trials
from .analysis import Analysis, Comparison, Design, Interval, analyse
from .compare import settle, still_to_run
from .harbor_job import Arm
from .model_server import ModelServer
from .prices import Model
from .proxy import Proxy, Served, read_log
from .script import Scene
from .sets import Task
from .swarm_seconds import read_lines, seconds

SWARM, ONE_WORKER, LEAD_ALONE = "swarm", "one-worker", "lead-alone"
#: Beside the three, to see what the look at the whole is worth. No term is about it.
WITHOUT_LOOK = "swarm-without-look"
#: Stands for the models in the statistics: there the arms differ by them, and nothing else is compared.
AS_SET = "as each arm is set"


@dataclass(frozen=True)
class Term:
    """One thing that has to hold."""

    rival: str
    what: Literal["solved", "time", "cost"]
    #: For `solved` the least gap in the solve rate, for the others the most, as a part of the rival's.
    limit: float
    words: str

    def value(self, found: Comparison) -> Interval | None:
        return getattr(found, self.what)

    def holds(self, value: float) -> bool:
        # A gap of exactly the limit is no miss, however it was rounded.
        return value >= self.limit - 1e-9 if self.what == "solved" else value <= self.limit + 1e-9


TERMS = (
    Term(ONE_WORKER, "solved", 0.0, "solves no fewer jobs than one agent with the workers' model"),
    Term(ONE_WORKER, "time", 1 / 1.5, "is at least 1.5 times as fast as one agent with the workers' model"),
    Term(ONE_WORKER, "cost", 2.5, "costs at most 2.5 times as much as one agent with the workers' model"),
    Term(LEAD_ALONE, "solved", -0.03, "solves at most 3 points fewer jobs than the lead's model alone"),
    Term(LEAD_ALONE, "cost", 0.5, "costs at most half as much as the lead's model alone"),
)


def arms(lead: str, worker: str, no_review: bool = False) -> list[Arm]:
    ours = harbor_job.arms()["blinkcode"]
    if no_review:
        ours = dataclasses.replace(ours, kwargs={**ours.kwargs, "settings": {"review": {"when": "never"}}})
    swarm = dataclasses.replace(
        ours,
        key=SWARM,
        label="A swarm",
        agent="blinkcode_bench.blinkcode_agent:BlinkCodeSwarm",
        kwargs={**ours.kwargs, "worker": worker},
        models=(lead, worker) if lead != worker else (lead,),
    )
    return [
        swarm,
        dataclasses.replace(
            swarm,
            key=WITHOUT_LOOK,
            label="A swarm without the look at the whole",
            kwargs={**swarm.kwargs, "look": False},
        ),
        dataclasses.replace(ours, key=ONE_WORKER, label="One agent, the workers' model", models=(worker,)),
        dataclasses.replace(ours, key=LEAD_ALONE, label="One agent, the lead's model", models=(lead,)),
    ]


def measure(rows: Iterable[Mapping[str, Any]], tasks: Sequence[Task], repeats: int) -> Analysis:
    """The usual statistics: paired by job, with intervals drawn over jobs."""
    design = Design(
        arms=(SWARM, ONE_WORKER, LEAD_ALONE),
        models=(AS_SET,),
        tasks=tuple((task.benchmark, task.name) for task in tasks),
        repeats=repeats,
    )
    return analyse(design, [{**row, "model": AS_SET} for row in rows if "arm" in row], ours=SWARM)


@dataclass(frozen=True)
class Answer:
    term: Term
    value: Interval | None

    @property
    def holds(self) -> bool:
        return self.value is not None and self.term.holds(self.value.estimate)

    @property
    def is_sure(self) -> bool:
        """The whole interval is on one side of the limit."""
        return self.value is not None and self.term.holds(self.value.low) == self.term.holds(self.value.high)

    def __str__(self) -> str:
        said = "yes" if self.holds else "NO "
        if self.value is None:
            return f"{said}  {self.term.words}: not measured"
        found = (self.value.estimate, self.value.low, self.value.high)
        if self.term.what == "solved":
            measured, low, high = (f"{100 * part:+.1f}" for part in found)
            measured += " points"
        else:
            measured, low, high = (f"{part:.2f}" for part in found)
            measured += " times"
        unsure = "" if self.is_sure else ", so more runs could turn it around"
        return f"{said}  {self.term.words}: {measured}, 95% interval {low} to {high}{unsure}"


def answers(found: Analysis) -> list[Answer]:
    against = {comparison.rival: comparison for comparison in found.comparisons}
    return [Answer(term, term.value(against[term.rival])) for term in TERMS]


def table(found: Analysis, chosen: Sequence[Arm], errors: Mapping[str, int], jobs: int) -> str:
    """One line for each arm, and whether every term holds."""
    lines = [
        f"{'':32} {'solved':>7} {'seconds':>8} {'dollars':>8} {'provider failed':>16} {'met errors':>11}"
    ]
    for arm in (arm for arm in chosen if arm.key in found.arms):
        row = found.arms[arm.key]
        lines.append(
            f"{arm.label:32} {row.solve_rate:7.1%} {row.agent_seconds:8.0f} {row.cost_usd:8.3f} "
            f"{row.lost_to_provider:16} {errors.get(arm.key, 0):11}"
        )
    given = answers(found)
    worth = all(answer.holds for answer in given)
    return "\n".join(
        [
            *lines,
            "",
            f"A swarm {'is' if worth else 'is NOT'} worth it on these jobs. It",
            *(f"  {answer}" for answer in given),
            "",
            f"{jobs} jobs of our own, each made of parts that can be done apart. They "
            "and their checks are public, so a model may have seen them. They say nothing about other work.",
        ]
    )


def errors_met(calls: Iterable[Mapping[str, Any]]) -> dict[str, int]:
    """Trials of each arm in which a call ended in an error of the provider, also when the harness got over
    it. More of them in one arm would make its times and its results worse through no fault of its own."""
    met: dict[str, set[str]] = {}
    for call in calls:
        if "provider_error" in call:
            met.setdefault(call["arm"], set()).add(call["trial"])
    return {arm: len(trials_of) for arm, trials_of in met.items()}


# The scripted model: it plays the lead, the workers and the review as they are asked.

#: What a file of a large job takes from its neighbours, also over several lines.
_IMPORT = re.compile(r"^from (?:\.|desk|everyday) import (\([^)]*\)|.*)", re.MULTILINE)
_NEIGHBOUR = re.compile(r"^\s*(?:from \. import|from \.\w+ import|import .* from '\./)", re.MULTILINE)


_SHARED = "shared"


@dataclass(frozen=True)
class Part:
    name: str
    #: What the reference solution writes for it, by path.
    files: Mapping[str, str]
    after: tuple[str, ...] = ()

    @property
    def test(self) -> str | None:
        """What an agent finds or writes for it."""
        path = next(iter(self.files))
        module = Path(path).stem.removeprefix("test_")
        if self.name == _SHARED:
            return None
        return f"tests/test_{module}.py" if path.endswith(".py") else f"tests/{module}.test.js"

    @property
    def check(self) -> str:
        if self.test is None:
            return f"python -m py_compile {' '.join(self.files)}"
        return f"{'python -m pytest -q' if self.test.endswith('.py') else 'node --test'} {self.test}"


def parts_of(task: Task) -> list[Part]:
    """What the reference solution writes: one part for each module with its test. In a large job, modules
    that have no test are there for the others and come first."""
    solution = (harbor_job.BENCH / task.path / "solution" / "solve.sh").read_text(encoding="utf-8")
    files = {path.removeprefix("/app/"): content for path, content in prove.files_of(solution)}
    together: dict[str, dict[str, str]] = {}
    for path, content in sorted(files.items(), key=lambda file: file[0].startswith("tests/")):
        together.setdefault(Path(path).stem.removeprefix("test_").replace("_", "-"), {})[path] = content
    if not swarm_tasks.is_large(task):
        users = {name for name, own in together.items() if _NEIGHBOUR.search("".join(own.values()))}
        others = tuple(name for name in together if name not in users)
        return [Part(name, own, others if name in users else ()) for name, own in together.items()]
    has_tests = {name for name, own in together.items() if any(path.startswith("tests/") for path in own)}
    # Where the job is about the modules alone, each of them is a part.
    alone = [name for name in together if has_tests and name not in has_tests]
    shared = {path: content for name in alone for path, content in together.pop(name).items()}
    first = [Part(_SHARED, shared)] if shared else []
    needs = (_SHARED,) if shared else ()
    parts = []
    for name, own in together.items():
        used = {word for line in _IMPORT.findall("".join(own.values())) for word in re.findall(r"\w+", line)}
        parts.append(
            Part(name, own, (*needs, *(other for other in together if other != name and other in used)))
        )
    return [*first, *parts]


def plan_of(parts: Sequence[Part]) -> dict[str, Any]:
    """The plan a good lead would propose. A module that uses its neighbours comes after them."""
    return {
        "tasks": [
            {
                "name": part.name,
                "goal": f"Write {' and '.join(part.files)} as the job describes it.",
                "files": list(dict.fromkeys([*part.files, *([part.test] if part.test else [])])),
                "lines": sum(content.count("\n") for content in part.files.values()),
                "check": part.check,
                "after": list(part.after),
            }
            for part in parts
        ],
        "check": "node --test" if (parts[-1].test or "").endswith(".js") else "python -m pytest -q",
    }


def _writes(part: Part, root: str = ".") -> str:
    folders = sorted({str(Path(path).parent) for path in part.files})
    files = [f"cat > {root}/{path} <<'END_OF_FILE'\n{text}END_OF_FILE\n" for path, text in part.files.items()]
    return f"cd {root} && mkdir -p {' '.join(folders)}\n" + "".join(files)


def scenes(task: Task) -> list[Scene]:
    """Workers and review first: what they are told holds the job as well."""
    folder = harbor_job.BENCH / task.path
    job = (folder / "instruction.md").read_text(encoding="utf-8").strip().splitlines()[0]
    parts = parts_of(task)
    workers = [
        Scene(when=f"# Your part: {part.name}\n", also=job, commands=(_writes(part),), calls=(("Land", {}),))
        for part in parts
    ]
    nothing = {"findings": [], "summary": "Nothing found."}
    return [
        # Of the two agents that work alone. A swarm has one of its own for the whole.
        prove.REVIEW,
        *workers,
        Scene("There is only this one look", also=job, calls=(("ReportFindings", nothing),)),
        Scene("You split one large job", also=job, calls=(("ProposePlan", plan_of(parts)),)),
        Scene(job, commands=tuple(_writes(part) for part in parts), say="Done."),
    ]


def where_the_seconds_went(run: Path) -> list[str]:
    """One line for each swarm of a run."""
    found = []
    for file in sorted((run / "jobs").glob("swarm*/*/agent/blinkcode.jsonl")):
        found.append(f"{file.parts[-4]}: {seconds(read_lines(file)) or 'never came to its end'}")
    return found


async def run(
    options: argparse.Namespace, chosen: Sequence[Arm], planned: Sequence[trials.Planned]
) -> str | None:
    models = {name: prices.model(name) for name in dict.fromkeys((options.lead, options.worker))}
    efforts = {options.worker: options.effort, options.lead: options.lead_effort or options.effort}
    server = None
    if options.scripted:
        server = ModelServer([scene for task in swarm_tasks.tasks() for scene in scenes(task)])
        await server.start()
        models = {name: prove.scripted(model, server.port) for name, model in models.items()}

    def served(model: Model) -> Served:
        variable = model.provider.key_variable
        key = f"sk-{secrets.token_hex(24)}" if options.scripted else os.environ.get(variable, "")
        return Served(model, efforts[model.name], key)

    first, *more = (served(model) for model in models.values())
    for model in models.values():
        # Nothing that is started from here on can read them.
        os.environ.pop(model.provider.key_variable, None)
    proxy = Proxy(first.model, first.effort, first.key, options.limit, options.out / "calls.jsonl", more=more)
    await proxy.start(options.proxy_host)
    bench = trials.Bench(
        folder=options.out,
        proxy=proxy,
        address=f"http://{options.proxy_host}:{proxy.port}",
        model=options.worker,
        effort=options.effort,
        trial_limit=options.trial_limit,
        pause=5 if options.scripted else 60,
    )
    try:
        await bench.run(planned, options.at_once, options.hours)
    finally:
        await proxy.stop()
        if server:
            await server.stop()
    return bench.halted


def parse(arguments: Sequence[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument(
        "--arms", nargs="+", choices=[SWARM, WITHOUT_LOOK, ONE_WORKER, LEAD_ALONE], help="only these"
    )
    parser.add_argument(
        "--small", action="store_true", help="the thirty small jobs in place of the large ones"
    )
    parser.add_argument(
        "--no-review",
        action="store_true",
        help="nobody looks at the change of one agent; a swarm always does",
    )
    parser.add_argument("--lead", default=prove.MODEL, help="plans and reviews; a name in prices.toml")
    parser.add_argument("--worker", default=prove.MODEL, help="does the parts; a name in prices.toml")
    parser.add_argument("--effort", default="high", help="of the workers' model")
    parser.add_argument("--lead-effort", help="of the lead's model; the same as --effort when left out")
    parser.add_argument("--repeats", type=int, default=1)
    parser.add_argument("--tasks", nargs="+", help="only these; no result comes of such a run")
    parser.add_argument("--blinkcode", type=Path, help="the program, in place of a build of this checkout")
    parser.add_argument("--out", type=Path, required=True, help="the folder of this run")
    parser.add_argument("--at-once", type=int, default=2, help="trials at the same time, the same for all")
    parser.add_argument("--proxy-host", default=prove.DOCKER_HOST)
    parser.add_argument("--limit", type=float, help="dollars for the models; the run stops before it")
    parser.add_argument("--trial-limit", type=float, default=5.0, help="dollars for one trial")
    parser.add_argument("--hours", type=float, help="no trial begins after this")
    parser.add_argument("--spend", action="store_true", help="really run, and pay")
    parser.add_argument("--scripted", action="store_true", help="really run, with the scripted model")
    options = parser.parse_args(arguments)
    options.out = options.out.resolve()
    if options.spend and options.scripted:
        parser.error("--scripted costs nothing, so it doesn't go with --spend")
    if options.spend and not (options.limit and options.hours):
        parser.error("--spend needs --limit and --hours")
    alone = {ONE_WORKER, LEAD_ALONE} & set(options.arms or (ONE_WORKER, LEAD_ALONE))
    if options.spend and options.lead == options.worker and len(alone) == 2:
        parser.error("with one model for both, two of the three arms are the same")
    if options.scripted:
        options.limit, options.hours = options.limit or 100.0, options.hours or 2.0
    return options


def describe(options: argparse.Namespace, chosen: Sequence[Arm], tasks: Sequence[Task]) -> dict[str, Any]:
    """Everything that makes two runs the same run."""
    models = {name: prices.model(name) for name in (options.lead, options.worker)}
    kinds = ("input", "cached_input", "output")
    return {
        "set": swarm_tasks.BENCHMARK,
        "scripted": options.scripted,
        "models": {name: {kind: getattr(model, kind) for kind in kinds} for name, model in models.items()},
        "efforts": [options.lead_effort or options.effort, options.effort],
        "repeats": options.repeats,
        "at_once": options.at_once,
        "trial_limit": options.trial_limit,
        "harbor": harbor_job.HARBOR_COMMIT,
        "terms": [dataclasses.asdict(term) for term in TERMS],
        "arms": {arm.key: dataclasses.asdict(arm) for arm in chosen},
        "tasks": [dataclasses.asdict(task) for task in tasks],
    }


def main(arguments: Sequence[str] | None = None) -> None:
    options = parse(arguments)
    tasks = [
        task
        for task in swarm_tasks.tasks()
        if (task.name in options.tasks if options.tasks else swarm_tasks.is_large(task) != options.small)
    ]
    every = arms(options.lead, options.worker, options.no_review)
    wanted = options.arms or (SWARM, ONE_WORKER, LEAD_ALONE)
    chosen = [arm for arm in every if arm.key in wanted]
    planned = trials.plan(chosen, tasks, options.repeats)
    waiting = still_to_run(options.out, planned)
    if not (options.spend or options.scripted):
        most = len(waiting) * options.trial_limit
        print(
            f"{len(waiting)} trials to run. Nobody has measured these jobs, so all that is known is the most"
        )
        print(f"they can cost: ${most:,.0f}, at ${options.trial_limit:g} for each. Nothing was run.")
        print("Add --spend with --limit and --hours to run it, or --scripted for a proof without cost.")
        return
    harbor_job.harbor()
    chosen = source.with_program(chosen, options.blinkcode)
    settle(options.out, describe(options, chosen, tasks))
    ready = {arm.key: arm for arm in chosen}
    waiting = [dataclasses.replace(trial, arm=ready[trial.arm.key]) for trial in waiting]
    if halted := asyncio.run(run(options, chosen, waiting)):
        sys.exit(f"Stopped: {halted}. The same command goes on from here.")
    ledger = trials.Ledger(options.out / "trials.jsonl")
    rows = [line for ended in ledger.ended.values() for line in ended]
    if options.tasks or options.arms:
        # A look at a few trials. The terms are for all jobs and all arms.
        shown = ("arm", "task", "repeat", "outcome", "why", "agent_seconds", "cost_usd", "calls")
        for row in rows:
            print(json.dumps({key: row.get(key) for key in shown}))
        for line in where_the_seconds_went(options.out):
            print(line)
    else:
        errors = errors_met(read_log(options.out / "calls.jsonl"))
        print(table(measure(rows, tasks, options.repeats), chosen, errors, len(tasks)))
    if options.scripted:
        print("\nThis was a proof with the scripted model. Its numbers say nothing about a swarm.")
        solved = {row["key"] for row in rows if row["outcome"] == "solved"}
        if missing := sorted(trial.key for trial in planned if trial.key not in solved):
            sys.exit(f"{len(missing)} of {len(planned)} trials were not solved, such as {missing[0]}")


if __name__ == "__main__":
    main()
