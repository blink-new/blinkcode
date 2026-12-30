"""Fair, resumable benchmark runner."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shlex
import subprocess
import time
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

from .atif import stream_json_to_atif
from .ledger import Ledger
from .manifest import Arm, arms
from .sets import Task, load_split

DEFAULT_PRICES = {"input": 0.25, "cached_input": 0.005, "output": 1.0}


def _key(arm: str, task: Task, repeat: int) -> str:
    return f"{arm}|{task.benchmark}|{task.task_id}|{repeat}"


def _config_hash(config: dict[str, Any]) -> str:
    return hashlib.sha256(json.dumps(config, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


@dataclass
class RunConfig:
    raw: dict[str, Any]

    @property
    def model(self) -> str: return str(self.raw["model"])
    @property
    def effort(self) -> str: return str(self.raw["effort"])
    @property
    def repeats(self) -> int: return int(self.raw.get("repeats", 1))
    @property
    def timeout(self) -> int: return int(self.raw.get("timeout_seconds", 10800))
    @property
    def budget(self) -> float: return float(self.raw.get("budget_usd", 0))
    @property
    def hours_limit(self) -> float: return float(self.raw.get("hours_limit", 0))

    def validate(self, *, scripted: bool) -> None:
        required = ("model", "provider", "endpoint", "effort", "precision", "timeout_seconds", "machine", "network_policy")
        missing = [key for key in required if key not in self.raw]
        if missing:
            raise ValueError(f"config missing fairness fields: {', '.join(missing)}")
        if self.repeats < 1 or self.timeout <= 0:
            raise ValueError("repeats and timeout_seconds must be positive")
        if not scripted and not self.raw.get("metering_proxy", False):
            raise ValueError("live runs require metering_proxy=true")
        if not scripted and self.raw.get("network_policy") == "disabled":
            raise ValueError("live provider runs need the proxy allowlist, not disabled network")
        if not scripted and self.hours_limit <= 0:
            raise ValueError("live runs require a positive hours_limit")


def load_config(path: str | Path) -> RunConfig:
    return RunConfig(json.loads(Path(path).read_text(encoding="utf-8")))


def expected_budget(config: RunConfig, task_count: int, arm_count: int) -> dict[str, float]:
    trials = task_count * arm_count * config.repeats
    # Conservative planning values are intentionally visible and overrideable.
    tokens_in = float(config.raw.get("estimate_input_tokens", 24_000))
    tokens_out = float(config.raw.get("estimate_output_tokens", 12_000))
    prices = config.raw.get("prices", DEFAULT_PRICES)
    model_usd = trials * (tokens_in * float(prices["input"]) + tokens_out * float(prices["output"])) / 1_000_000
    sandbox = config.raw.get("sandbox_usd_per_trial", 0.0)
    sandbox_usd = trials * float(sandbox)
    seconds = trials * config.timeout
    return {"trials": trials, "model_usd": model_usd, "sandbox_usd": sandbox_usd, "total_usd": model_usd + sandbox_usd, "hours": seconds / 3600}


def run(config: RunConfig, *, split_path: str, requested_set: str, results_dir: str,
        allow_held_out: bool, scripted: bool, scores_path: str | None = None) -> int:
    config.validate(scripted=scripted)
    output = Path(results_dir)
    output.mkdir(parents=True, exist_ok=True)
    tasks = load_split(split_path, requested_set, allow_held_out=allow_held_out, audit_path=output / "set-access.jsonl")
    selected_arms = arms(list(config.raw.get("arms", [])))
    estimate = expected_budget(config, len(tasks), len(selected_arms))
    if not scripted and (estimate["total_usd"] > config.budget or estimate["hours"] > config.hours_limit):
        raise RuntimeError(f"planned run exceeds budget guard: ${estimate['total_usd']:.2f}, {estimate['hours']:.2f} hours")
    task_root = Path(config.raw["task_root"]) if config.raw.get("task_root") else None
    if not scripted and task_root is None:
        raise ValueError("live runs require task_root with private task instructions")
    scores: dict[str, float] = {}
    if scores_path:
        scores = json.loads(Path(scores_path).read_text(encoding="utf-8"))
    ledger = Ledger(output / "ledger.jsonl")
    started = time.monotonic()
    count = 0
    # Interleave arms per task, then repeats, so arms share provider time windows.
    for task in tasks:
        for repeat in range(config.repeats):
            for arm in selected_arms:
                key = _key(arm.name, task, repeat)
                if not ledger.reserve(key, {"arm": arm.name, "version": arm.version, "task": task.as_dict()}):
                    continue
                if config.hours_limit > 0 and time.monotonic() - started > config.hours_limit * 3600:
                    ledger.finish(key, state="abandoned", error="hours limit reached before start")
                    raise RuntimeError("hours limit reached")
                path_base = output / f"{hashlib.sha256(key.encode()).hexdigest()[:16]}"
                try:
                    if scripted:
                        line = json.dumps({"type": "result", "role": "assistant", "content": "SCRIPTED_OK", "usage": {"prompt_tokens": 10, "completion_tokens": 5, "cost_usd": 0}})
                        lines = [line]
                        status = "success"
                        infra = None
                    else:
                        instruction_path = task_root / task.benchmark / f"{task.task_id}.md"
                        if not instruction_path.is_file():
                            raise FileNotFoundError(f"missing task instruction: {instruction_path}")
                        prompt = instruction_path.read_text(encoding="utf-8")
                        command = arm.command.format(prompt=shlex.quote(prompt), model=shlex.quote(config.model), effort=shlex.quote(config.effort), max_budget_usd=shlex.quote(str(config.budget)))
                        env = os.environ.copy()
                        env.update({"BENCHMARK_ARM": arm.name, "BENCHMARK_MODEL": config.model, "BENCHMARK_EFFORT": config.effort, "BENCHMARK_PROXY_URL": config.raw["endpoint"], "OPENAI_BASE_URL": config.raw["endpoint"], "OPENAI_API_BASE": config.raw["endpoint"], "ANTHROPIC_BASE_URL": config.raw["endpoint"], "CODEX_API_BASE": config.raw["endpoint"]})
                        # A fresh home prevents any rival from using a real login.
                        with __import__("tempfile").TemporaryDirectory(prefix="blink-bench-home-") as home:
                            env.update({"HOME": home, "XDG_CONFIG_HOME": home, "BLINKCODE_HOME": home})
                            completed = subprocess.run(command, shell=True, capture_output=True, text=True, timeout=config.timeout, env=env, check=False)
                        lines = completed.stdout.splitlines()
                        status = "success" if completed.returncode == 0 else "failed"
                        infra = completed.stderr[-2_000:] if completed.returncode != 0 else None
                    trajectory = stream_json_to_atif(lines, task_id=task.task_id, harness=arm.name, model=config.model, version=arm.version, output_path=path_base.with_suffix(".atif.json"))
                    finish_kinds = {"result", "done", "message_stop", "turn.completed", "response.completed"}
                    has_finish = any(event.get("kind") in finish_kinds for event in trajectory.get("events", []))
                    if not has_finish:
                        status = "failed"
                        infra = "stream ended without a finish event"
                    elif trajectory.get("metadata", {}).get("malformed_stream_lines", 0):
                        status = "failed"
                        infra = "malformed stream event"
                    score = scores.get(key, scores.get(f"{arm.name}|{task.task_id}|{repeat}"))
                    result = {
                        "schema_version": 1, "key": key, "arm": arm.name, "version": arm.version,
                        "benchmark": task.benchmark, "task_id": task.task_id, "repeat": repeat,
                        "model": config.model, "provider": config.raw["provider"], "endpoint": config.raw["endpoint"],
                        "effort": config.effort, "precision": config.raw["precision"], "timeout_seconds": config.timeout,
                        "machine": config.raw["machine"], "network_policy": config.raw["network_policy"],
                        "config_sha256": _config_hash(config.raw), "status": status,
                        "score": score, "infrastructure_failure": infra, "trajectory": str(path_base.with_suffix(".atif.json")),
                        "usage": trajectory.get("usage", {}), "finished_at": datetime.now(timezone.utc).isoformat(),
                    }
                    result_path = path_base.with_suffix(".json")
                    result_path.write_text(json.dumps(result, sort_keys=True, indent=2) + "\n", encoding="utf-8")
                    ledger.finish(key, state="completed" if status == "success" else "failed", result_file=str(result_path))
                    count += 1
                except subprocess.TimeoutExpired:
                    ledger.finish(key, state="infrastructure_failure", error="timeout")
                    raise RuntimeError(f"{key} timed out")
                except Exception as error:
                    ledger.finish(key, state="infrastructure_failure", error=str(error))
                    raise
    print(json.dumps({"completed": count, "estimate": estimate, "results": str(output)}, indent=2))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", required=True)
    parser.add_argument("--split", default=None)
    parser.add_argument("--set", dest="requested_set", default="development", choices=("development", "held_out"))
    parser.add_argument("--results", default=None)
    parser.add_argument("--allow-held-out", action="store_true")
    parser.add_argument("--scripted", action="store_true", help="use the local scripted model and spend $0")
    parser.add_argument("--scores")
    args = parser.parse_args()
    config = load_config(args.config)
    return run(config, split_path=args.split or config.raw["split"], requested_set=args.requested_set,
               results_dir=args.results or config.raw["results_dir"], allow_held_out=args.allow_held_out,
               scripted=args.scripted, scores_path=args.scores)

if __name__ == "__main__":
    raise SystemExit(main())
