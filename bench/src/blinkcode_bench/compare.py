"""Compares harnesses on the same model. Without --spend it only says what the run would cost.

    export DEEPSEEK_API_KEY=...
    uv run --group harbor python -m blinkcode_bench.compare --set development \\
        --model deepseek-v4.1-flash-1214 --effort high --repeats 3 --out results/runs/dev-1
    ... --limit 60 --hours 4 --spend    # the same with these three is the run itself

The same command takes a stopped run up again. A finished trial is never run, or paid for, twice.
"""

from __future__ import annotations

import argparse
import asyncio
import dataclasses
import json
import os
import sys
from collections import Counter
from collections.abc import Sequence
from pathlib import Path
from typing import Any

from . import estimate, harbor_job, prices, sets, source, trials
from .harbor_job import Arm
from .prices import Model
from .proxy import Proxy, read_log


def describe(
    options: argparse.Namespace, model: Model, arms: Sequence[Arm], tasks: Sequence[sets.Task]
) -> dict[str, Any]:
    """Everything that makes two runs the same run."""
    return {
        "set": options.set,
        "model": options.model,
        "prices": {name: getattr(model, name) for name in ("input", "cached_input", "output")},
        "effort": options.effort,
        "repeats": options.repeats,
        "environment": options.environment,
        "trial_limit": options.trial_limit,
        "harbor": harbor_job.HARBOR_COMMIT,
        "arms": {arm.key: dataclasses.asdict(arm) for arm in arms},
        "ablation": options.ablation,
        "blinkcode_settings": options.blinkcode_settings,
        "blinkcode_measure": options.blinkcode_measure,
        "tasks": [dataclasses.asdict(task) for task in tasks],
    }


def settle(folder: Path, described: dict[str, Any]) -> None:
    """The design is written down before the first trial, and a folder never holds two designs.

    The commit is the one the run began with. Going on after a later commit is the same run: what counts,
    the hash of each program among it, is compared.
    """
    # In the form the file gives back, where a tuple is a list.
    described = json.loads(json.dumps(described))
    file = folder / "run.json"
    if not file.exists():
        folder.mkdir(parents=True, exist_ok=True)
        file.write_text(json.dumps({"commit": sets.commit(), **described}, indent=1) + "\n")
        return
    written = json.loads(file.read_text())
    if changed := sorted(key for key in described if described[key] != written.get(key)):
        raise SystemExit(f"{folder} holds a run with other settings: {', '.join(changed)}. Use a new folder.")


def still_to_run(folder: Path, planned: Sequence[trials.Planned]) -> list[trials.Planned]:
    ledger = trials.Ledger(folder / "trials.jsonl")
    return [trial for trial in planned if ledger.next_attempt(trial.key) is not None]


def announce(found: estimate.Estimate, spent: float, cloud: bool) -> str:
    lines = [
        f"{found.trials} trials to run; ${spent:.2f} spent so far in this folder.",
        f"Model:   about ${found.dollars:,.0f} (${found.dollars_low:,.0f} to ${found.dollars_high:,.0f}, "
        "by how frugal the harness is)",
        f"Machine: about ${found.sandbox_dollars:,.0f}" if cloud else "Machine: this one",
        f"Time:    about {found.hours:,.1f} hours",
        f"Based on our own runs for {found.from_own_runs} of these trials, on public runs for the others.",
    ]
    if found.unknown:
        lines.append(f"NOT INCLUDED, because nobody has measured it: {', '.join(found.unknown)}")
    return "\n".join(lines)


async def run(options: argparse.Namespace, model: Model, planned: Sequence[trials.Planned]) -> str | None:
    key = os.environ.pop(model.provider.key_variable, "")
    proxy = Proxy(model, options.effort, key, options.limit, options.out / "calls.jsonl")
    await proxy.start(options.proxy_host, options.proxy_port)
    address = options.proxy_address or f"http://{options.proxy_host}:{proxy.port}"
    bench = trials.Bench(
        folder=options.out,
        proxy=proxy,
        address=address,
        model=options.model,
        effort=options.effort,
        trial_limit=options.trial_limit,
        environment=options.environment,
    )
    try:
        await bench.run(planned, options.at_once, options.hours)
    finally:
        await proxy.stop()
    return bench.halted


def parse(arguments: Sequence[str] | None = None) -> argparse.Namespace:
    known = harbor_job.arms()
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--set", choices=("development", "held_out"), required=True)
    parser.add_argument("--open-held-out", action="store_true", help="this is the one final run")
    parser.add_argument("--why", default="", help="the reason, written down with the time")
    parser.add_argument("--model", required=True, help="a name in prices.toml")
    parser.add_argument("--effort", required=True)
    parser.add_argument("--arms", nargs="+", choices=sorted(known), default=sorted(known))
    parser.add_argument(
        "--blinkcode", type=Path, help="the program to test, in place of a build of this checkout"
    )
    parser.add_argument(
        "--ablation",
        choices=(
            "baseline",
            "review-off",
            "reminder-off",
            "own-addresses",
            "own-look",
            "many-edits",
            "edit-list",
            "larger-reads",
        ),
        default="baseline",
        help="one Blink Code switch to remove for a paired run; use a new --out folder for each value",
    )
    parser.add_argument(
        "--review-when",
        choices=("always", "large", "never"),
        help="set Blink Code's review policy explicitly for this run",
    )
    parser.add_argument(
        "--measure",
        help="comma-separated Blink Code measurement switches, such as own-look,own-addresses",
    )
    parser.add_argument("--repeats", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True, help="the folder of this run")
    parser.add_argument(
        "--measured", type=Path, nargs="*", default=[], help="folders of earlier runs to estimate from"
    )
    parser.add_argument("--at-once", type=int, default=4)
    parser.add_argument("--environment", default="docker", help="where Harbor runs the containers")
    parser.add_argument("--proxy-host", default="172.17.0.1")
    parser.add_argument("--proxy-port", type=int, default=0)
    parser.add_argument("--proxy-address", help="how containers elsewhere reach the proxy")
    parser.add_argument("--limit", type=float, help="dollars for the model; the run stops before it")
    parser.add_argument(
        "--trial-limit", type=float, default=5.0, help="dollars for one trial, the same for every arm"
    )
    parser.add_argument("--hours", type=float, help="no trial begins after this")
    parser.add_argument("--spend", action="store_true", help="really run, and pay")
    options = parser.parse_args(arguments)
    settings: dict[str, Any] = {}
    if options.review_when:
        settings["review"] = {"when": options.review_when}
    if options.ablation == "review-off":
        if options.review_when:
            parser.error("--ablation review-off cannot be combined with --review-when")
        settings["review"] = {"when": "never"}
    elif options.ablation == "reminder-off":
        settings["models"] = {options.model: {"remindToCheck": False}}
    elif options.ablation == "own-look":
        settings["review"] = {"when": "always"}
    measures = [part.strip() for part in (options.measure or "").split(",") if part.strip()]
    if options.ablation in {
        "own-addresses",
        "own-look",
        "many-edits",
        "edit-list",
        "larger-reads",
    }:
        measures.append(options.ablation)
    unknown = sorted(set(measures) - {"own-look", "own-addresses", "many-edits", "edit-list", "larger-reads"})
    if unknown or len(measures) != len(set(measures)):
        parser.error("--measure accepts each registered switch at most once")
    options.blinkcode_settings = settings or None
    options.blinkcode_measure = ",".join(measures) or None
    options.out = options.out.resolve()
    if options.spend and not (options.limit and options.hours):
        parser.error("--spend needs --limit and --hours")
    return options


def main(arguments: Sequence[str] | None = None) -> None:
    options = parse(arguments)
    model = prices.model(options.model)
    known = harbor_job.arms()
    arms = [known[key] for key in options.arms]
    try:
        # Counting what a run costs opens nothing.
        tasks = (
            sets.tasks(options.set, open_held_out=options.open_held_out, why=options.why)
            if options.spend
            else sets.listed(options.set)
        )
    except sets.Refused as reason:
        raise SystemExit(str(reason)) from None
    planned = trials.plan(arms, tasks, options.repeats)
    waiting = still_to_run(options.out, planned)
    own = estimate.own_use([options.out, *options.measured], options.model, options.effort)
    cloud = options.environment != "docker"
    found = estimate.estimate(waiting, model, options.effort, options.at_once, own, cloud)
    spent = sum(call["cost_usd"] for call in read_log(options.out / "calls.jsonl"))
    print(announce(found, spent, cloud))
    if not options.spend:
        print("Nothing was run. Add --spend with --limit and --hours to run it.")
        return
    harbor_job.harbor()
    ready = {
        arm.key: arm
        for arm in source.with_program(
            arms,
            options.blinkcode,
            settings=options.blinkcode_settings,
            measure=options.blinkcode_measure,
            max_budget_usd=options.trial_limit,
        )
    }
    settle(options.out, describe(options, model, list(ready.values()), tasks))
    waiting = [dataclasses.replace(trial, arm=ready[trial.arm.key]) for trial in waiting]
    halted = asyncio.run(run(options, model, waiting))
    ledger = trials.Ledger(options.out / "trials.jsonl")
    outcomes = Counter(
        f"{line['arm']} {line['outcome']}" for ended in ledger.ended.values() for line in ended
    )
    for name, count in sorted(outcomes.items()):
        print(f"{count:5} {name}")
    if halted:
        sys.exit(f"Stopped: {halted}. The same command goes on from here.")


if __name__ == "__main__":
    main()
