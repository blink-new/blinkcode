"""Runs every arm on every task, counts every trial, and never pays twice for one.

**What a trial is worth** follows from what happened, by the same rule for every arm, and never from who ran:

1. The provider or the machine failed: no score. It is tried again, at most twice, and always shown.
   The provider failed if the last call the proxy saw ended in an error of the provider. An error the
   harness got over changes nothing. The task's result plays no part in this, so nobody gains a second try.
   The machine failed if the harness was never started, or if the grader could give no grade.
2. The harness failed or ran out of time: 0, whatever the grader says.
3. Otherwise the task's own grader decides: 1 for the full reward, else 0.
4. If the machine breaks in every try after the harness was started, the harness may be what breaks it: 0.
"""

from __future__ import annotations

import asyncio
import dataclasses
import json
import os
import time
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Literal

from . import answers, harbor_job
from .harbor_job import Arm, Finished
from .proxy import Proxy
from .sets import Task

Outcome = Literal[
    "solved", "failed", "harness_failed", "timed_out", "provider_failed", "machine_failed", "stopped"
]
#: Outcomes that say something about the harness.
COUNTED: frozenset[str] = frozenset({"solved", "failed", "looked_up", "harness_failed", "timed_out"})
#: Failures of others, tried again.
AGAIN: frozenset[str] = frozenset({"provider_failed", "machine_failed"})
ATTEMPTS = 3
#: So many failures of the provider in a row are an outage. Going on would use up everybody's attempts.
OUTAGE = 10
#: Seconds between two signs that the bench is alive.
SIGN_OF_LIFE = 5

#: Harbor's names for a harness that used up the memory, which is the same for every arm. Harbor doesn't
#: grade such a trial.
MEMORY_ERRORS: frozenset[str] = frozenset({"SandboxLikelyOutOfMemoryError", "MemoryLimitExceededError"})
#: Its names for a harness that ended badly in another way. Any name that is in neither list is trouble of
#: the machine, or of Harbor, and never counts against a harness.
HARNESS_ERRORS: frozenset[str] = frozenset(
    """NonZeroAgentExitCodeError ApiError ApiRateLimitError ApiUsageLimitError ApiInternalServerError
    ApiOverloadedError ApiConnectionClosedError ApiResponseStalledError OutputTokenExceededError
    ContextWindowExceededError UnknownApiError ApiProviderResourceNotFoundError AgentSafetyRefusalError
    AgentAuthenticationError ModelNotFoundError AgentVersionTooOldError UnsupportedModelParametersError
    NetworkConnectionError""".split()
)


@dataclass(frozen=True)
class Planned:
    arm: Arm
    task: Task
    repeat: int

    @property
    def key(self) -> str:
        return f"{self.arm.key}|{self.task.benchmark}|{self.task.name}|{self.repeat}"


def plan(chosen: Sequence[Arm], tasks: Sequence[Task], repeats: int) -> list[Planned]:
    """All arms do a task side by side and take turns in going first, so that none gets the better hours."""
    ordered = []
    for repeat in range(repeats):
        for number, task in enumerate(tasks):
            first = (number + repeat) % len(chosen)
            ordered += [Planned(arm, task, repeat) for arm in (*chosen[first:], *chosen[:first])]
    return ordered


def judge(finished: Finished | None, calls: Sequence[dict[str, Any]]) -> tuple[Outcome, str]:
    """The rule at the top of this file. Returns the outcome and why."""
    stops = {call.get("stopped") for call in calls}
    if "run_limit" in stops:
        return "stopped", "the spending limit of the run was reached"
    if "provider_refused" in stops:
        return "stopped", "the provider refused our key"
    if calls and "provider_error" in calls[-1]:
        return "provider_failed", calls[-1]["provider_error"]
    if finished is None:
        return "machine_failed", "Harbor ended without a result"
    trouble = f"{finished.exception}: {finished.message}" if finished.exception else ""
    if not finished.agent_ran:
        return "machine_failed", trouble or "the harness was never started"
    if finished.exception in MEMORY_ERRORS:
        return "harness_failed", trouble
    if finished.reward is None:
        return "machine_failed", trouble or "the grader gave no grade"
    if finished.exception == "AgentTimeoutError":
        return "timed_out", trouble
    if finished.exception in HARNESS_ERRORS:
        return "harness_failed", trouble
    if finished.exception:
        return "machine_failed", trouble
    return ("solved" if finished.reward >= 1 else "failed"), f"reward {finished.reward:g}"


class Ledger:
    """One line when a trial begins and one when it ends, on disk before anything goes on."""

    def __init__(self, file: Path):
        self.file = file
        self.begun: dict[str, int] = {}
        self.ended: dict[str, list[dict[str, Any]]] = {}
        if file.exists():
            for line in file.read_text(encoding="utf-8").splitlines():
                self._take(json.loads(line))

    def _take(self, line: dict[str, Any]) -> None:
        if line["event"] == "begun":
            self.begun[line["key"]] = line["attempt"]
        else:
            self.ended.setdefault(line["key"], []).append(line)

    def write(self, event: Literal["begun", "ended"], key: str, attempt: int, **more: Any) -> None:
        line = {"event": event, "at": time.time(), "key": key, "attempt": attempt, **more}
        self.file.parent.mkdir(parents=True, exist_ok=True)
        with self.file.open("a", encoding="utf-8") as file:
            file.write(json.dumps(line) + "\n")
            file.flush()
            os.fsync(file.fileno())
        self._take(line)

    def cut_off(self, key: str) -> int | None:
        """The attempt that began and never ended, if there is one."""
        attempt = self.begun.get(key)
        done = {line["attempt"] for line in self.ended.get(key, [])}
        return attempt if attempt is not None and attempt not in done else None

    def next_attempt(self, key: str) -> int | None:
        """None if this trial needs nothing more: it has a score, or was tried often enough."""
        ended = self.ended.get(key, [])
        if any(line["outcome"] in COUNTED for line in ended):
            return None
        if sum(line["outcome"] in AGAIN for line in ended) >= ATTEMPTS:
            return None
        return self.begun.get(key, 0) + 1


Start = Callable[[dict[str, Any], Path, str], Any]
Fetch = Callable[[str, Path], Any]
Fit = Callable[["Planned", Path], Any]


async def _fit(trial: Planned, home: Path) -> Arm:
    """The arm as it can be installed in this task's container: where there is no internet, from a kit."""
    from . import kits

    if trial.task.path and kits.needs_kit(trial.arm):
        # It would try to install itself in a container that may have no internet.
        raise harbor_job.Refused(f"{trial.arm.label} can't be installed for a task from a folder yet")
    if trial.task.path or not kits.needs_kit(trial.arm) or not kits.is_offline(home, trial.task.package):
        return trial.arm
    return await kits.fitted(trial.arm)


def _receipt(finished: Finished | None) -> dict[str, Any]:
    """Read the final receipt from Blink Code's public trajectory, when this arm emits one."""
    if not finished or not finished.trajectory or not finished.trajectory.exists():
        return {}
    try:
        payload = json.loads(finished.trajectory.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}
    result = (payload.get("extra") or {}).get("result") or {}
    receipt = result.get("receipt")
    return receipt if isinstance(receipt, dict) else {}


def _trajectory_metrics(finished: Finished | None) -> dict[str, float | int | None]:
    """Count edit and read choices from the public ATIF trajectory, when one exists."""
    empty = {
        "answers": None,
        "edits": None,
        "edits_per_answer": None,
        "read_calls": None,
        "sed_n_calls": None,
    }
    if not finished or not finished.trajectory or not finished.trajectory.exists():
        return empty
    try:
        payload = json.loads(finished.trajectory.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return empty

    answers = edits = read_calls = sed_n_calls = 0
    stack = [payload]
    while stack:
        trajectory = stack.pop()
        for step in trajectory.get("steps", []):
            if step.get("source") != "agent":
                continue
            answers += 1
            for call in step.get("tool_calls") or []:
                name = str(call.get("function_name", "")).lower()
                arguments = call.get("arguments")
                if name == "edit":
                    edits += len(arguments.get("edits", [])) if isinstance(arguments, dict) else 1
                if name == "read":
                    read_calls += 1
                if name in {"bash", "shell", "exec", "exec_command", "shell_command", "local_shell"}:
                    text = (
                        json.dumps(arguments, ensure_ascii=False)
                        if isinstance(arguments, dict)
                        else str(arguments)
                    )
                    sed_n_calls += int("sed -n" in text)
        stack.extend(
            item for item in (trajectory.get("subagent_trajectories") or []) if isinstance(item, dict)
        )
    return {
        "answers": answers,
        "edits": edits,
        "edits_per_answer": edits / answers if answers else None,
        "read_calls": read_calls,
        "sed_n_calls": sed_n_calls,
    }


@dataclass
class Bench:
    folder: Path
    proxy: Proxy
    #: Where the containers reach the proxy.
    address: str
    model: str
    effort: str
    trial_limit: float
    environment: str = "docker"
    #: Seconds before a trial that failed through others is tried again.
    pause: float = 60
    #: Runs a job, fetches a task, makes an arm fit for it. Only the tests put something else here.
    start: Start = harbor_job.run
    fetch: Fetch = harbor_job.fetch
    fit: Fit = _fit

    def __post_init__(self) -> None:
        self.ledger = Ledger(self.folder / "trials.jsonl")
        self.halted: str | None = None
        self._provider_failures = 0
        #: The last sign of life of the bench that worked in this folder before.
        self._last_seen = self._alive().stat().st_mtime if self._alive().exists() else None

    async def run(self, planned: Iterable[Planned], at_once: int, hours: float) -> None:
        """Works through the plan in order. Stops beginning new trials at a limit."""
        until = time.monotonic() + hours * 3600
        alive = asyncio.create_task(self._sign_of_life())
        try:
            await self._work(planned, at_once, until, hours)
        finally:
            alive.cancel()

    async def _sign_of_life(self) -> None:
        """Harbor outlives a bench that is killed. A harness that then loses the proxy fails through us."""
        while True:
            self._alive().touch()
            await asyncio.sleep(SIGN_OF_LIFE)

    async def _work(self, planned: Iterable[Planned], at_once: int, until: float, hours: float) -> None:
        # What ended while nobody was looking is taken in first.
        due = [trial for trial in planned if self._due(trial) is not None]
        for task in sorted({trial.task for trial in due}, key=lambda task: (task.benchmark, task.name)):
            if task.path:
                # Harbor knows no hash of a folder, so it is compared here.
                task.check()
            else:
                await self.fetch(task.package, self._home())
        arms = await asyncio.gather(*(self.fit(trial, self._home()) for trial in due))
        waiting = iter([dataclasses.replace(trial, arm=arm) for trial, arm in zip(due, arms, strict=True)])

        async def worker() -> None:
            for trial in waiting:
                while self.halted is None and (attempt := self._due(trial)) is not None:
                    if time.monotonic() > until:
                        self.halted = f"the {hours:g} hours are over"
                        return
                    if self.ledger.ended.get(trial.key, [{}])[-1].get("outcome") in AGAIN:
                        await asyncio.sleep(self.pause)
                    await self._attempt(trial, attempt)

        async with asyncio.TaskGroup() as group:
            for _ in range(at_once):
                group.create_task(worker())

    def _models(self, trial: Planned) -> tuple[str, ...]:
        return trial.arm.models or (self.model,)

    def _due(self, trial: Planned) -> int | None:
        """The number of the next attempt, after taking in one that ended while nobody was looking."""
        if (attempt := self.ledger.cut_off(trial.key)) is not None:
            finished = harbor_job.read(self._jobs() / self._name(trial, attempt))
            if finished is not None and self._was_alive_until(finished):
                self._end(trial, attempt, finished)
            else:
                self._close(trial, attempt)
        return self.ledger.next_attempt(trial.key)

    async def _attempt(self, trial: Planned, attempt: int) -> None:
        name = self._name(trial, attempt)
        job = harbor_job.config(
            trial.arm,
            name=name,
            folder=self._jobs(),
            task=trial.task.for_harbor(),
            model=self.model,
            effort=self.effort,
            address=self.address,
            environment=self.environment,
        )
        token = self.proxy.admit(name, trial.arm.key, self.trial_limit, self._models(trial))
        self.ledger.write("begun", trial.key, attempt)
        try:
            finished = await self.start(job, self._home(), token)
        except harbor_job.Refused as reason:
            # The trial has no end in the book, so the next start of the run takes it up again.
            self.halted = str(reason)
            return
        finally:
            self.proxy.dismiss(token)
        self._end(trial, attempt, finished)

    def _end(self, trial: Planned, attempt: int, finished: Finished | None) -> None:
        calls = self.proxy.calls(self._name(trial, attempt))
        outcome, why = judge(finished, calls)
        if outcome == "machine_failed" and finished and finished.agent_ran:
            before = self.ledger.ended.get(trial.key, [])
            broken = sum(
                line["outcome"] == "machine_failed" and line.get("agent_ran", False) for line in before
            )
            if broken + 1 >= ATTEMPTS:
                outcome, why = "harness_failed", f"the machine broke in each of {ATTEMPTS} tries: {why}"
        self._provider_failures = self._provider_failures + 1 if outcome == "provider_failed" else 0
        if outcome == "stopped":
            self.halted = why
        elif self._provider_failures >= OUTAGE:
            self.halted = f"the provider failed {OUTAGE} trials in a row, last with: {why}"
        receipt = _receipt(finished)
        trajectory_metrics = _trajectory_metrics(finished)
        found = dataclasses.asdict(finished) if finished else {}
        found.pop("trajectory", None)
        self.ledger.write(
            "ended",
            trial.key,
            attempt,
            arm=trial.arm.key,
            version=trial.arm.version,
            benchmark=trial.task.benchmark,
            task=trial.task.name,
            ref=trial.task.ref,
            repeat=trial.repeat,
            model=" + ".join(self._models(trial)),
            effort=" + ".join(self.proxy.served[name].effort for name in self._models(trial)),
            outcome=outcome,
            why=why,
            score=(1 if outcome == "solved" else 0) if outcome in COUNTED else None,
            has_trajectory=bool(finished and finished.trajectory),
            signs=answers.signs(finished.trajectory) if finished and outcome == "solved" else [],
            receipt_review=receipt.get("review"),
            receipt_not_reviewed=receipt.get("not_reviewed"),
            receipt_reviewed=bool(receipt.get("review")),
            calls=len(calls),
            cost_usd=sum(call["cost_usd"] for call in calls),
            **{
                f"{kind}_tokens": sum(call[f"{kind}_tokens"] for call in calls)
                for kind in ("input", "cached", "output")
            },
            cache_read_input_tokens=sum(call["cached_tokens"] for call in calls),
            **trajectory_metrics,
            **found,
        )

    def _close(self, trial: Planned, attempt: int) -> None:
        """Written down at once: after a second crash nobody could tell any more what the first one broke."""
        calls = self.proxy.calls(self._name(trial, attempt))
        cost = sum(call["cost_usd"] for call in calls)
        why = "the bench ended before the harness was done"
        self.ledger.write("ended", trial.key, attempt, outcome="stopped", why=why, score=None, cost_usd=cost)

    def _was_alive_until(self, finished: Finished) -> bool:
        """Whether the bench, and the proxy with it, was there until the harness was done."""
        seen = self._last_seen
        return seen is not None and finished.agent_ended is not None and finished.agent_ended <= seen

    def _alive(self) -> Path:
        self.folder.mkdir(parents=True, exist_ok=True)
        return self.folder / "alive"

    def _home(self) -> Path:
        return self.folder / "home"

    def _jobs(self) -> Path:
        return self.folder / "jobs"

    @staticmethod
    def _name(trial: Planned, attempt: int) -> str:
        return f"{trial.key.replace('|', '--')}--{attempt}"
