"""Harbor agent adapter for the Blink Code static musl release."""
from __future__ import annotations

import json
import os
import shlex
from pathlib import Path
from typing import Any

from bench.atif import stream_json_to_atif

try:  # Harbor is installed in the evaluation image, not in this source checkout.
    from harbor.agents import AgentCapabilities, BaseInstalledAgent, with_prompt_template
except ImportError:  # Keep importable for linting and scripted tests.
    try:
        from harbor.agents.base import AgentCapabilities, BaseInstalledAgent, with_prompt_template
    except ImportError:
        class AgentCapabilities:  # type: ignore[no-redef]
            def __init__(self, **kwargs: Any):
                self.__dict__.update(kwargs)

        class BaseInstalledAgent:  # type: ignore[no-redef]
            def __init__(self, *args: Any, **kwargs: Any):
                del args, kwargs

        def with_prompt_template(function: Any) -> Any:  # type: ignore[no-redef]
            return function


class BlinkCode(BaseInstalledAgent):
    """Run one pinned Blink Code binary in a Harbor task container."""

    capabilities = AgentCapabilities(base_url=True)

    def __init__(self, *, binary_path: str | None = None, release_url: str | None = None,
                 release_sha256: str | None = None, model: str | None = None,
                 effort: str | None = None, max_budget_usd: float | None = None, **kwargs: Any):
        super().__init__(**kwargs)
        self.binary_path = binary_path or os.environ.get("BLINKCODE_BINARY")
        self.release_url = release_url or os.environ.get("BLINKCODE_RELEASE_URL")
        self.release_sha256 = release_sha256 or os.environ.get("BLINKCODE_RELEASE_SHA256")
        self.model = model or os.environ.get("BENCHMARK_MODEL", "deepseek/deepseek-v4.1-flash-1214")
        self.effort = effort or os.environ.get("BENCHMARK_EFFORT", "high")
        self.max_budget_usd = max_budget_usd if max_budget_usd is not None else float(os.environ.get("BENCHMARK_MAX_BUDGET_USD", "0"))

    @staticmethod
    def name() -> str:
        return "blink-code"

    async def install(self, environment: Any) -> None:
        if self.binary_path:
            source = shlex.quote(self.binary_path)
            command = f"install -Dm755 {source} /usr/local/bin/blinkcode"
        elif self.release_url and self.release_sha256:
            url = shlex.quote(self.release_url)
            digest = shlex.quote(self.release_sha256)
            command = (
                "set -eu; tmp=$(mktemp); "
                f"curl --fail --location --retry 2 {url} -o \"$tmp\"; "
                f"printf '%s  %s\\n' {digest} \"$tmp\" | sha256sum -c -; "
                "install -Dm755 \"$tmp\" /usr/local/bin/blinkcode; rm -f \"$tmp\""
            )
        else:
            raise RuntimeError("set BLINKCODE_BINARY or a pinned BLINKCODE_RELEASE_URL and SHA256")
        await self.exec_as_agent(environment, command=command)

    async def configure(self, environment: Any) -> None:
        # The task stays offline after setup. The proxy URL and key are inherited
        # through the environment, while the model profile is deterministic.
        endpoint = os.environ.get("BENCHMARK_PROXY_URL", os.environ.get("OPENAI_BASE_URL", ""))
        config = json.dumps({"model": self.model, "effort": self.effort, "base_url": endpoint}, separators=(",", ":"))
        command = f"mkdir -p .blinkcode; printf '%s' {shlex.quote(config)} > .blinkcode/settings.local.json"
        await self.exec_as_agent(environment, command=command)

    @with_prompt_template
    async def run(self, instruction: str, environment: Any, context: Any) -> Any:
        command = (
            "blinkcode -p {prompt} --output-format stream-json --model {model} "
            "--effort {effort} --permission-mode bypass --max-budget-usd {budget}"
        ).format(prompt=shlex.quote(instruction), model=shlex.quote(self.model), effort=shlex.quote(self.effort), budget=shlex.quote(str(self.max_budget_usd)))
        return await self.exec_as_agent(environment, command=command)

    def get_version_command(self) -> str:
        return "blinkcode --version"

    async def populate_context_post_run(self, task_dir: Path, context: Any) -> None:
        """Convert stream-json output to the public ATIF trajectory artifact."""
        candidates = [task_dir / "stdout.txt", task_dir / "agent" / "stdout.txt", task_dir / "run" / "stdout.txt"]
        source = next((path for path in candidates if path.exists()), None)
        lines = source.read_text(encoding="utf-8", errors="replace").splitlines() if source else []
        trajectory_path = task_dir / "trajectory.json"
        trajectory = stream_json_to_atif(lines, task_id=str(getattr(context, "task_id", "unknown")), harness=self.name(), model=self.model, version=self.get_version_command(), output_path=trajectory_path)
        if hasattr(context, "trajectory"):
            context.trajectory = trajectory
        if hasattr(context, "trajectory_path"):
            context.trajectory_path = trajectory_path


# Harbor accepts either the class or a factory in different minor releases.
Agent = BlinkCode
