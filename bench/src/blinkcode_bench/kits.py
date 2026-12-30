"""Harnesses for tasks without internet, installed beforehand.

The containers of DeepSWE have no internet, not even while a harness is installed. Harbor can open it only
for the whole trial, and then a harness could fetch the answers. So Harbor's own adapter installs each
harness once in an empty container with internet, what it put there is packed, and the pack is unpacked in
the task's container. Everything else is done by Harbor's adapter as ever.
"""

from __future__ import annotations

import asyncio
import dataclasses
import json
import tomllib
from collections import defaultdict
from pathlib import Path
from typing import override

from harbor.agents.installed.base import BaseInstalledAgent
from harbor.agents.installed.claude_code import ClaudeCode as HarborClaudeCode
from harbor.agents.installed.kimi_code import KimiCode as HarborKimiCode
from harbor.agents.installed.opencode_v2 import OpenCodeV2 as HarborOpenCodeV2
from harbor.environments.base import BaseEnvironment

from . import harbor_job, rivals
from .harbor_job import BENCH, HARBOR_COMMIT, Arm

EMPTY_TASK = BENCH / "kits" / "empty-task"
FOLDER = BENCH / ".kits"
#: What never runs there: builds for other systems, and what the installers kept for next time.
_LEFT_OUT = ("*/cli-linux-*-musl", "*/cli-linux-*-baseline", "root/.nvm/.cache", "root/.nvm/.git")
#: Where Harbor's adapters put a harness, seen from the root folder.
_PLACES = ("root/.nvm", "root/.local", "root/.harbor", "usr/local/bin/node", "usr/local/bin/codex")


def kit_file(name: str, version: str) -> Path:
    """One for each version of the harness and of Harbor."""
    return FOLDER / f"{name}-{version}-harbor-{HARBOR_COMMIT[:7]}.tgz"


class _FromKit(BaseInstalledAgent):
    """In place of the installation: unpack, and check that it is the version that was asked for."""

    @override
    async def install(self, environment: BaseEnvironment) -> None:
        kit = kit_file(self.name(), str(self._version))
        await environment.upload_file(kit, "/tmp/harness-kit.tgz")
        unpack = 'test "$HOME" = /root && tar xzf /tmp/harness-kit.tgz -C / && rm /tmp/harness-kit.tgz'
        await self.exec_as_root(environment, command=unpack)
        if not await self.is_requested_version_installed(environment):
            raise RuntimeError(f"{kit.name} doesn't bring {self.name()} {self._version}")


class ClaudeCode(_FromKit, HarborClaudeCode):
    pass


class Codex(_FromKit, rivals.Codex):
    pass


class OpenCodeV2(_FromKit, HarborOpenCodeV2):
    pass


class Pi(_FromKit, rivals.Pi):
    pass


class KimiCode(_FromKit, HarborKimiCode):
    pass


#: For each agent of arms.toml the one that installs it from a kit.
_CLASSES: dict[str, type[_FromKit]] = {
    "claude-code": ClaudeCode,
    f"{rivals.__name__}:Codex": Codex,
    "opencode-v2": OpenCodeV2,
    f"{rivals.__name__}:Pi": Pi,
    "kimi-code": KimiCode,
}


def with_kit(arm: Arm) -> Arm:
    """The same arm, installed from its kit."""
    return dataclasses.replace(arm, agent=f"{__name__}:{_CLASSES[arm.agent].__name__}")


def needs_kit(arm: Arm) -> bool:
    """Our own agent brings its one file along and needs nothing from the internet."""
    return arm.agent in _CLASSES


def is_offline(home: Path, package: str) -> bool:
    """Whether a fetched task forbids the internet. Only that setting is read."""
    name, _, digest = package.partition("@sha256:")
    file = home / ".cache" / "harbor" / "tasks" / "packages" / name / digest / "task.toml"
    environment = tomllib.loads(file.read_text())["environment"]
    return environment.get("network_mode", "public") != "public" or not environment.get(
        "allow_internet", True
    )


async def _docker(*words: str) -> str:
    process = await asyncio.create_subprocess_exec(
        "docker", *words, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE
    )
    out, error = await process.communicate()
    if process.returncode:
        raise RuntimeError(f"docker {' '.join(words[:2])} failed: {error.decode(errors='replace')[-500:]}")
    return out.decode().strip()


#: One for each harness: several trials may ask for the same kit at once.
_making: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)


async def fitted(arm: Arm) -> Arm:
    """The arm with its kit, made now if it is the first time."""
    async with _making[arm.key]:
        if not kit_file(_CLASSES[arm.agent].name(), arm.version).exists():
            await _make(arm)
    return with_kit(arm)


async def _make(arm: Arm) -> None:
    kit, folder = kit_file(_CLASSES[arm.agent].name(), arm.version), FOLDER
    folder.mkdir(parents=True, exist_ok=True)
    # Harbor's own adapter, without our settings for the model: they have no part in an installation.
    plain = dataclasses.replace(arm, agent=_CLASSES[arm.agent].name(), kwargs={}, env={})
    job = harbor_job.config(
        plain, name=f"install-{arm.key}", folder=folder / "jobs", task={"path": str(EMPTY_TASK)},
        model="none", effort="high", address="http://127.0.0.1:9", environment="docker",
    )  # fmt: skip
    job |= {"install_only": True, "environment": {"type": "docker", "kwargs": {"keep_containers": True}}}
    await harbor_job.run(job, folder / "home", "no-token")
    [result] = (folder / "jobs" / job["job_name"]).glob("*/result.json")
    trouble = json.loads(result.read_text()).get("exception_info")
    project = f"{result.parent.name.lower()}__env"
    container = await _docker("ps", "-aq", "--filter", f"label=com.docker.compose.project={project}")
    if not container:
        raise harbor_job.Refused(f"the container in which {arm.label} was installed is gone ({project})")
    try:
        if trouble:
            raise harbor_job.Refused(
                f"{arm.label} could not be installed: {trouble['exception_message'][-800:]}"
            )
        await _docker("start", container)
        there = " ".join(f"$([ -e /{place} ] && echo {place})" for place in _PLACES)
        without = " ".join(f"--exclude='{name}'" for name in _LEFT_OUT)
        await _docker("exec", container, "sh", "-c", f"tar czf /tmp/kit.tgz -C / {without} {there}")
        partial = kit.with_suffix(".partial")
        await _docker("cp", f"{container}:/tmp/kit.tgz", str(partial))
        partial.replace(kit)
    finally:
        # Its small image stays: the next kit may be in the middle of using it.
        await _docker("rm", "-f", container)
