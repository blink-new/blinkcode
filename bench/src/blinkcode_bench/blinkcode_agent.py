"""Blink Code as a Harbor agent: `harbor run -a blinkcode_bench.blinkcode_agent:BlinkCode`.

Its static binary is uploaded, so nothing is installed in the task's container. It runs
`blinkcode -p --output-format stream-json`, whose lines are read for tokens, dollars and the trajectory.
"""

from __future__ import annotations

import hashlib
import json
import shlex
import uuid
from collections.abc import Iterable
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, override

from harbor.agents.agent_auth_resolution import ModelConnectionSpec, ProviderAccess
from harbor.agents.capabilities import AgentCapabilities
from harbor.agents.installed.base import BaseInstalledAgent, with_prompt_template
from harbor.environments.base import BaseEnvironment
from harbor.models.agent.context import AgentContext
from harbor.models.model_api_format import ModelApiFormat
from harbor.models.trajectories import (
    Agent,
    FinalMetrics,
    Metrics,
    Observation,
    ObservationResult,
    Step,
    ToolCall,
    Trajectory,
)

#: What Blink Code calls the provider of its settings, and the variable with the key.
PROVIDER, KEY = "bench", "BLINKCODE_BENCH_KEY"
_PROTOCOLS = {
    ModelApiFormat.OPENAI_CHAT_COMPLETIONS: "chat",
    ModelApiFormat.OPENAI_RESPONSES: "responses",
    ModelApiFormat.ANTHROPIC_MESSAGES: "messages",
}


class BlinkCode(BaseInstalledAgent):
    capabilities = AgentCapabilities(base_url=True, atif=True)
    MODEL_CONNECTION = ModelConnectionSpec(
        agent_provider_access=ProviderAccess(
            api_key_candidate_names=[KEY], base_url_candidate_names=["BLINKCODE_BENCH_URL"]
        ),
        api_key_destination_names={"default": KEY},
        supported_api_formats=list(_PROTOCOLS),
        default_api_format_by_provider={"default": ModelApiFormat.OPENAI_CHAT_COMPLETIONS},
    )
    _OUTPUT = "blinkcode.jsonl"

    def __init__(
        self,
        *args: Any,
        binary: str,
        sha256: str,
        effort: str | None = None,
        context_window: int | None = None,
        max_output_tokens: int | None = None,
        max_budget_usd: float | None = None,
        settings: dict[str, Any] | None = None,
        measure: str | None = None,
        **kwargs: Any,
    ):
        super().__init__(*args, **kwargs)
        self._binary = Path(binary)
        self._sha256 = sha256
        self._effort = effort
        self._sizes = {"contextWindow": context_window, "maxOutputTokens": max_output_tokens}
        self._max_budget_usd = max_budget_usd
        self._extra_settings = settings or {}
        self._measure = measure

    @staticmethod
    @override
    def name() -> str:
        return "blinkcode"

    @override
    def get_version_command(self) -> str:
        return "blinkcode --version"

    @override
    def parse_version(self, stdout: str) -> str:
        return stdout.strip().removeprefix("blinkcode").strip()

    @override
    async def install(self, environment: BaseEnvironment) -> None:
        found = hashlib.sha256(self._binary.read_bytes()).hexdigest()
        if found != self._sha256:
            raise RuntimeError(f"{self._binary} has the hash {found}, and this run is for {self._sha256}")
        # /tmp is the one folder every environment can upload to.
        remote = f"/tmp/blinkcode-{uuid.uuid4().hex}"
        await environment.upload_file(self._binary, remote)
        await self.exec_as_root(
            environment, command=f"install -Dm755 {remote} /usr/local/bin/blinkcode && rm -f {remote}"
        )

    def settings(self) -> dict[str, Any]:
        """Where the model is, and how large it is. The key stays in the environment."""
        access = self.model_connection
        protocol = _PROTOCOLS[access.model_api_format or ModelApiFormat.OPENAI_CHAT_COMPLETIONS]
        provider = {"baseUrl": access.execution_base_url, "protocol": protocol, "apiKeyEnv": KEY}
        sizes = {name: size for name, size in self._sizes.items() if size}
        base = {"providers": {PROVIDER: provider}, "models": {self._model(): sizes}}
        return merge_settings(base, self._extra_settings)

    def _model(self) -> str:
        return self.model_connection.model_id or ""

    @override
    @with_prompt_template
    async def run(self, instruction: str, environment: BaseEnvironment, context: AgentContext) -> None:
        task = f"/tmp/blinkcode-task-{uuid.uuid4().hex}.txt"
        await self._upload_config_text(
            environment, content=instruction, remote_path=task, filename="instruction.txt"
        )
        words = [
            "blinkcode", "-p", "--output-format", "stream-json", "--permission-mode", "bypass",
            "--model", f"{PROVIDER}:{self._model()}", "--settings", json.dumps(self.settings()),
        ]  # fmt: skip
        if self._effort:
            words += ["--effort", self._effort]
        if self._max_budget_usd is not None:
            words += ["--max-budget-usd", str(self._max_budget_usd)]
        output = shlex.quote(str(self.environment_logs_dir / self._OUTPUT))
        # The exit code of the program counts, not that of `tee`. Errors stay out of the JSON.
        command = f"set -o pipefail; {shlex.join(words)} <{task} | tee {output}"
        env = dict(self.model_connection.env)
        if self._measure:
            env["BLINKCODE_MEASURE"] = self._measure
        await self.exec_as_agent(environment, command=command, env=env)

    @override
    def populate_context_post_run(self, context: AgentContext) -> None:
        file = self.logs_dir / self._OUTPUT
        if not file.exists():
            return
        lines = read_lines(file.read_text(encoding="utf-8", errors="replace"))
        trajectory = to_trajectory(lines, self._model())
        if trajectory is None:
            return
        target = self.logs_dir / "trajectory.json"
        target.write_text(json.dumps(trajectory.to_json_dict(), indent=2) + "\n", encoding="utf-8")
        if total := trajectory.final_metrics:
            context.n_input_tokens = total.total_prompt_tokens
            context.n_cache_tokens = total.total_cached_tokens
            context.n_output_tokens = total.total_completion_tokens
            context.cost_usd = total.total_cost_usd


def merge_settings(base: dict[str, Any], extra: dict[str, Any]) -> dict[str, Any]:
    """Overlay one registered ablation without dropping the generated provider profile."""
    merged = dict(base)
    for key, value in extra.items():
        if isinstance(value, dict) and isinstance(merged.get(key), dict):
            nested = dict(merged[key])
            for child, child_value in value.items():
                if isinstance(child_value, dict) and isinstance(nested.get(child), dict):
                    nested[child] = {**nested[child], **child_value}
                else:
                    nested[child] = child_value
            merged[key] = nested
        else:
            merged[key] = value
    return merged


def read_lines(text: str) -> list[dict[str, Any]]:
    """The JSON lines of a run. A last line that was cut off when the run was killed is left out."""
    lines = []
    for line in text.splitlines():
        try:
            value = json.loads(line)
        except ValueError:
            continue
        if isinstance(value, dict):
            lines.append(value)
    return lines


def to_trajectory(lines: Iterable[dict[str, Any]], model: str) -> Trajectory | None:
    """The trajectory of the main agent, with those of its subagents inside. None if nothing happened."""
    start: dict[str, Any] = {}
    by_agent: dict[str | None, list[dict[str, Any]]] = {None: []}
    result: dict[str, Any] = {}
    for line in lines:
        kind = line.get("type")
        if kind == "init":
            start = line
        elif kind == "result":
            result = line
        else:
            by_agent.setdefault(line.get("agent_id"), []).append(line)
    agent = Agent(name="blinkcode", version=str(start.get("version", "unknown")), model_name=model)
    session = start.get("session_id")
    parts = {name: _Steps(events) for name, events in by_agent.items()}
    main = parts.pop(None)
    if not main.steps:
        return None
    others = [
        Trajectory(
            agent=agent, trajectory_id=name, session_id=session, steps=part.steps, final_metrics=part.total()
        )
        for name, part in parts.items()
        if part.steps
    ]
    return Trajectory(
        agent=agent,
        session_id=session,
        steps=main.steps,
        final_metrics=_sum([main, *parts.values()], steps=len(main.steps)),
        subagent_trajectories=others or None,
        extra={
            "result": {
                key: result.get(key) for key in ("reason", "exit_code", "error", "receipt", "not_reviewed")
            }
        }
        if result
        else None,
    )


class _Steps:
    """Turns the events of one agent into steps: one for each message, results beside their calls."""

    def __init__(self, events: Iterable[dict[str, Any]]):
        self.steps: list[Step] = []
        self.used: list[Metrics] = []
        #: What a call used comes just before the message it made. A side call makes none.
        self._waiting: Metrics | None = None
        for event in events:
            if event["type"] == "message_added":
                self._message(event["message"], event.get("at"))
            elif event["type"] == "usage_updated":
                self._usage(event)

    def _message(self, message: dict[str, Any], at: int | None) -> None:
        parts = message.get("parts") or []
        if message["role"] == "tool":
            for part in parts:
                if part.get("type") == "tool_result":
                    self._result(part)
            return
        text = "\n".join(part["text"] for part in parts if part.get("type") == "text")
        common: dict[str, Any] = {
            "step_id": len(self.steps) + 1,
            "timestamp": datetime.fromtimestamp(at / 1000, UTC).isoformat() if at else None,
            "message": text,
        }
        if message["role"] != "assistant":
            source = "system" if message["role"] == "system" else "user"
            self.steps.append(Step(source=source, **common))
            return
        thought = "\n".join(part["text"] for part in parts if part.get("type") == "reasoning")
        calls = [
            ToolCall(
                tool_call_id=part["id"], function_name=part["name"], arguments=_arguments(part["arguments"])
            )
            for part in parts
            if part.get("type") == "tool_call"
        ]
        self.steps.append(
            Step(
                source="agent",
                reasoning_content=thought or None,
                tool_calls=calls or None,
                metrics=self._waiting,
                **common,
            )
        )
        self._waiting = None

    def _result(self, part: dict[str, Any]) -> None:
        text = "\n".join(piece.get("text", f"[{piece.get('type')}]") for piece in part.get("content") or [])
        for step in reversed(self.steps):
            if any(call.tool_call_id == part["call_id"] for call in step.tool_calls or []):
                found = ObservationResult(source_call_id=part["call_id"], content=text)
                step.observation = Observation(
                    results=[*(step.observation.results if step.observation else []), found]
                )
                return

    def _usage(self, event: dict[str, Any]) -> None:
        usage = event["usage"]
        metrics = Metrics(
            prompt_tokens=usage["input"],
            completion_tokens=usage["output"],
            cached_tokens=usage["cache_read"],
            cost_usd=(event.get("cost") or {}).get("usd"),
        )
        self.used.append(metrics)
        self._waiting = metrics

    def total(self) -> FinalMetrics:
        return _sum([self], steps=len(self.steps))


def _sum(parts: Iterable[_Steps], steps: int) -> FinalMetrics:
    used = [metrics for part in parts for metrics in part.used]
    costs = [metrics.cost_usd for metrics in used if metrics.cost_usd is not None]
    return FinalMetrics(
        total_prompt_tokens=sum(metrics.prompt_tokens or 0 for metrics in used),
        total_completion_tokens=sum(metrics.completion_tokens or 0 for metrics in used),
        total_cached_tokens=sum(metrics.cached_tokens or 0 for metrics in used),
        total_cost_usd=sum(costs) if costs else None,
        total_steps=steps,
    )


def _arguments(text: str) -> dict[str, Any]:
    """The model may have written something that isn't an object; it is kept as it came."""
    try:
        found = json.loads(text or "{}")
    except ValueError:
        found = None
    return found if isinstance(found, dict) else {"as_written": text}
