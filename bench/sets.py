"""Public task split and held-out access guard.

The catalog contains identifiers and benchmark names only. Task prompts and
answer material stay in the benchmark's own checkout or task container.
"""
from __future__ import annotations

import hashlib
import json
import random
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

SPLIT_VERSION = 1


class HeldOutAccessError(PermissionError):
    """Raised when held-out data is requested without an explicit opt-in."""


@dataclass(frozen=True)
class Task:
    benchmark: str
    task_id: str
    split: str

    def as_dict(self) -> dict[str, str]:
        return {"benchmark": self.benchmark, "task_id": self.task_id, "split": self.split}


def _catalog_tasks(catalog: dict[str, Any]) -> list[Task]:
    tasks: list[Task] = []
    for split in ("development", "held_out"):
        groups = catalog.get(split, {})
        if not isinstance(groups, dict):
            raise ValueError(f"catalog.{split} must be an object of benchmark to IDs")
        for benchmark, ids in groups.items():
            if not isinstance(ids, list) or any(not isinstance(item, str) for item in ids):
                raise ValueError(f"catalog.{split}.{benchmark} must be a list of string IDs")
            tasks.extend(Task(benchmark, task_id, split) for task_id in ids)
    if len({(task.benchmark, task.task_id) for task in tasks}) != len(tasks):
        raise ValueError("task IDs must be unique within a benchmark")
    return tasks


def catalog_digest(catalog: dict[str, Any]) -> str:
    payload = json.dumps(catalog, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(payload).hexdigest()


def make_split(catalog: dict[str, Any], seed: int) -> dict[str, Any]:
    """Create a deterministic registration artifact without reading task content."""
    tasks = _catalog_tasks(catalog)
    rng = random.Random(seed)
    development = [task for task in tasks if task.split == "development"]
    held_out = [task for task in tasks if task.split == "held_out"]
    # Shuffle only within each split so task order cannot encode an outcome.
    rng.shuffle(development)
    rng.shuffle(held_out)
    return {
        "version": SPLIT_VERSION,
        "seed": seed,
        "created_at": datetime.now(timezone.utc).isoformat(),
        "catalog_sha256": catalog_digest(catalog),
        "development": [task.as_dict() for task in development],
        "held_out": [task.as_dict() for task in held_out],
    }


def load_split(path: str | Path, requested_set: str, *, allow_held_out: bool = False,
               audit_path: str | Path | None = None) -> list[Task]:
    if requested_set not in {"development", "held_out"}:
        raise ValueError("set must be development or held_out")
    source = Path(path)
    payload = json.loads(source.read_text(encoding="utf-8"))
    rows = payload.get(requested_set)
    if not isinstance(rows, list):
        raise ValueError(f"split file has no {requested_set} list")
    tasks = [Task(str(row["benchmark"]), str(row["task_id"]), requested_set) for row in rows]
    if audit_path is not None:
        audit = Path(audit_path)
        audit.parent.mkdir(parents=True, exist_ok=True)
        entry = {
            "at": datetime.now(timezone.utc).isoformat(),
            "set": requested_set,
            "explicit_held_out_flag": bool(allow_held_out),
            "split_sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
            "task_count": len(tasks),
        }
        with audit.open("a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry, sort_keys=True) + "\n")
    if requested_set == "held_out" and not allow_held_out:
        raise HeldOutAccessError(
            "held-out results require --allow-held-out and are logged before execution"
        )
    return tasks
