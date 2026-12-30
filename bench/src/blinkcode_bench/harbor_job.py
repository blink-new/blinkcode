"""One trial through `harbor run`: its containers, its adapters and the task's own grader do the work."""

from __future__ import annotations

import asyncio
import importlib.metadata
import json
import os
import shutil
import signal
import sys
import tomllib
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any

from .wire import Format

BENCH = Path(__file__).resolve().parents[2]
ARMS = BENCH / "arms.toml"
#: The Harbor this was written against and is locked to in pyproject.toml.
HARBOR_VERSION = "0.32.0"
HARBOR_COMMIT = "c2ba50d22c7456f6d099af8527049d8da1d06c96"
_FORMATS: dict[Format, str] = {
    "chat": "openai_chat_completions",
    "responses": "openai_responses",
    "messages": "anthropic_messages",
}
#: The variable that carries a trial's token. It is worth nothing outside the proxy.
TOKEN = "BENCH_TOKEN"
#: What Harbor says when Docker didn't answer in time, before it has begun anything.
NO_DOCKER = "Docker daemon is not running"
DOCKER_PAUSES = (5.0, 20.0, 60.0)


@dataclass(frozen=True)
class Arm:
    key: str
    label: str
    #: The name of Harbor's adapter, or `module:Class` for our own.
    agent: str
    version: str
    #: How it runs without a person, in words for the result.
    unattended: str
    format: Format
    #: Goes behind the proxy's address, because clients add different ends to it.
    path: str = ""
    kwargs: dict[str, Any] = field(default_factory=dict)
    env: dict[str, str] = field(default_factory=dict)
    #: The models it uses, for arms that differ in just that. The first is the one Harbor is told.
    #: Empty means the model of the run.
    models: tuple[str, ...] = ()


def arms(file: Path = ARMS) -> dict[str, Arm]:
    return {key: Arm(key=key, **entry) for key, entry in tomllib.loads(file.read_text()).items()}


def harbor() -> str:
    """The path of the pinned `harbor` command. Anything else is an error: there is no other way to run."""
    try:
        found = importlib.metadata.distribution("harbor")
    except importlib.metadata.PackageNotFoundError:
        raise RuntimeError("Harbor is not installed. Run this with `uv run --group harbor`.") from None
    origin = found.read_text("direct_url.json") or ""
    if found.version != HARBOR_VERSION or HARBOR_COMMIT not in origin:
        raise RuntimeError(
            f"This needs Harbor {HARBOR_VERSION} at {HARBOR_COMMIT[:7]}, "
            f"not {found.version} from {origin or 'PyPI'}"
        )
    command = Path(sys.executable).with_name("harbor")
    if not command.exists():
        raise RuntimeError(f"Harbor is installed, but {command} is missing")
    return str(command)


def _filled(settings: Any, words: dict[str, str]) -> Any:
    """The settings of an arm with `{effort}` and `{model}` put in, also in names."""
    if isinstance(settings, dict):
        return {_filled(name, words): _filled(value, words) for name, value in settings.items()}
    if isinstance(settings, list):
        return [_filled(value, words) for value in settings]
    return words.get(settings, settings) if isinstance(settings, str) else settings


def config(
    arm: Arm,
    *,
    name: str,
    folder: Path,
    task: dict[str, str],
    model: str,
    effort: str,
    address: str,
    environment: str,
) -> dict[str, Any]:
    """The job file. Nothing of the task is changed: not its time, its machine or its network."""
    model = arm.models[0] if arm.models else model
    words = {"{effort}": effort, "{model}": model}
    agent: dict[str, Any] = {
        ("import_path" if ":" in arm.agent else "name"): arm.agent,
        "model_name": f"deepseek/{model}",
        "base_url": address + arm.path,
        "model_api_key_name": TOKEN,
        "model_api_format": _FORMATS[arm.format],
        "kwargs": {"version": arm.version, **_filled(arm.kwargs, words)},
        "env": _filled(arm.env, words),
    }
    return {
        "job_name": name,
        "jobs_dir": str(folder),
        "n_samples": 1,
        "n_concurrent_trials": 1,
        # Retries follow one rule for all arms, in trials.py.
        "retry": {"max_retries": 0},
        "environment": {"type": environment},
        "agents": [agent],
        "tasks": [task],
    }


def clean_environment(home: Path, token: str) -> dict[str, str]:
    """All that Harbor sees of the machine it runs on: no key and no login of the person who started it."""
    kept = {
        name: os.environ[name]
        for name in ("PATH", "LANG", "DOCKER_HOST", "XDG_RUNTIME_DIR")
        if name in os.environ
    }
    return {**kept, "HOME": str(home), TOKEN: token, "HARBOR_TELEMETRY": "0"}


class Refused(RuntimeError):
    """Harbor itself gave up. No harness is to blame, and trying again doesn't help before that is solved."""


@dataclass(frozen=True)
class Finished:
    """What Harbor says about a trial."""

    #: What the task's grader gave, or None if there is no grade.
    reward: float | None
    #: Harbor's name for what went wrong, or None.
    exception: str | None
    message: str
    #: False if the harness itself was never started.
    agent_ran: bool
    #: When the harness was done, in seconds since 1970.
    agent_ended: float | None
    agent_seconds: float | None
    trial_seconds: float | None
    #: The harness's own trajectory in ATIF, if it wrote one.
    trajectory: Path | None


def read(job: Path) -> Finished | None:
    """The result Harbor wrote, or None if the trial never came to an end."""
    for file in job.glob("*/result.json"):
        result = json.loads(file.read_text())
        if not result.get("finished_at"):
            return None
        trouble = result.get("exception_info") or {}
        rewards = (result.get("verifier_result") or {}).get("rewards") or {}
        trajectory = file.parent / "agent" / "trajectory.json"
        return Finished(
            reward=rewards.get("reward"),
            exception=trouble.get("exception_type"),
            message=_shortened(trouble.get("exception_message") or ""),
            agent_ran=bool((result.get("agent_execution") or {}).get("started_at")),
            agent_ended=_moment((result.get("agent_execution") or {}).get("finished_at")),
            agent_seconds=_seconds(result.get("agent_execution")),
            trial_seconds=_seconds(result),
            trajectory=trajectory if trajectory.exists() else None,
        )
    return None


def _shortened(message: str) -> str:
    """Its beginning and its end: Harbor begins with the whole command, and the reason comes last."""
    return message if len(message) <= 1000 else f"{message[:200]} … {message[-800:]}"


def _moment(text: str | None) -> float | None:
    return datetime.fromisoformat(text.replace("Z", "+00:00")).timestamp() if text else None


def _seconds(span: dict[str, Any] | None) -> float | None:
    begin, end = (_moment((span or {}).get(key)) for key in ("started_at", "finished_at"))
    return None if begin is None or end is None else end - begin


async def fetch(package: str, home: Path, target: Path | None = None) -> None:
    """Gets a task by the hash that was written down, into Harbor's own store or into a folder to read.

    A task is fetched before its first trial. Trials that all fetch it at once delete it under each other.
    """
    home.mkdir(parents=True, exist_ok=True)
    where = ["--output-dir", str(target), "--overwrite"] if target else ["--cache"]
    process = await asyncio.create_subprocess_exec(
        harbor(), "download", package, *where,
        env=clean_environment(home, ""), stdin=asyncio.subprocess.DEVNULL,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT,
    )  # fmt: skip
    output, _ = await process.communicate()
    if process.returncode:
        raise Refused(f"{package} could not be fetched: {output.decode(errors='replace').strip()[-800:]}")


async def run(job: dict[str, Any], home: Path, token: str) -> Finished | None:
    """Runs one job to its end. Whoever stops the bench stops Harbor too, which removes its containers."""
    folder = Path(job["jobs_dir"]) / job["job_name"]
    if folder.exists():
        # A trial that was cut off. Its calls stay in the proxy's log.
        shutil.move(folder, folder.with_name(f"{folder.name}.cut-off-{datetime.now():%H%M%S%f}"))
    Path(job["jobs_dir"]).mkdir(parents=True, exist_ok=True)
    home.mkdir(parents=True, exist_ok=True)
    file = Path(job["jobs_dir"]) / f"{job['job_name']}.job.json"
    file.write_text(json.dumps(job, indent=1))
    log_file = file.with_suffix(".log")
    # Harbor waits ten seconds for Docker, and a machine that has just started or is busy needs more.
    for pause in (*DOCKER_PAUSES, None):
        with log_file.open("wb") as log:
            process = await asyncio.create_subprocess_exec(
                harbor(), "run", "--config", str(file), "--yes",
                env=clean_environment(home, token), stdin=asyncio.subprocess.DEVNULL, stdout=log, stderr=log,
                start_new_session=True,
            )  # fmt: skip
            try:
                await process.wait()
            except asyncio.CancelledError:
                process.send_signal(signal.SIGINT)
                await process.wait()
                raise
        finished = read(folder)
        if finished is not None or not process.returncode:
            return finished
        said = log_file.read_text(errors="replace").strip()[-1500:]
        if pause is None or NO_DOCKER not in said:
            raise Refused(f"Harbor gave up on {file.name}:\n{said}")
        await asyncio.sleep(pause)
    return None
