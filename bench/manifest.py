"""Pinned harness manifest and fairness validation."""
from __future__ import annotations

from dataclasses import dataclass
from typing import Final

RIVAL_PINS: Final[dict[str, str]] = {
    "blinkcode": "source-tree",
    "claude-code": "2.1.358",
    "opencode": "2.7.0",
    "codex": "0.180.0",
    "pi": "1.12.0",
    "deepseek-harness": "pinned-commit-required",
    "kimi-code": "2.12.0",
}

RIVAL_COMMANDS: Final[dict[str, str]] = {
    "blinkcode": "blinkcode -p {prompt} --output-format stream-json --model {model} --effort {effort} --permission-mode bypass --max-budget-usd {max_budget_usd}",
    "claude-code": "claude -p {prompt} --output-format stream-json --model {model} --effort {effort}",
    "opencode": "opencode run --format json --model {model} --prompt {prompt}",
    "codex": "codex exec --json --model {model} --effort {effort} {prompt}",
    "pi": "pi --print --json --model {model} --effort {effort} {prompt}",
    "deepseek-harness": "deepseek-harness run --json --model {model} --effort {effort} {prompt}",
    "kimi-code": "kimi --print --json --model {model} --effort {effort} {prompt}",
}

@dataclass(frozen=True)
class Arm:
    name: str
    version: str
    command: str


def arms(names: list[str]) -> list[Arm]:
    unknown = sorted(set(names) - set(RIVAL_PINS))
    if unknown:
        raise ValueError(f"unknown arms: {', '.join(unknown)}")
    return [Arm(name, RIVAL_PINS[name], RIVAL_COMMANDS[name]) for name in names]
