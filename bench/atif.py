"""ATIF trajectory writer for stream-json output."""
from __future__ import annotations

import json
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterable


def _event_kind(event: dict[str, Any]) -> str:
    kind = event.get("type") or event.get("event") or event.get("role")
    return str(kind) if kind is not None else "unknown"


def stream_json_to_atif(lines: Iterable[str], *, task_id: str, harness: str, model: str,
                        version: str, output_path: str | Path) -> dict[str, Any]:
    """Preserve every valid stream event and collect usage without inventing text."""
    events: list[dict[str, Any]] = []
    usage: dict[str, Any] = {}
    malformed = 0
    for line in lines:
        raw = line.strip()
        if not raw:
            continue
        if raw.startswith("data:"):
            raw = raw[5:]
        if raw == "[DONE]":
            continue
        try:
            event = json.loads(raw)
        except json.JSONDecodeError:
            malformed += 1
            continue
        if not isinstance(event, dict):
            malformed += 1
            continue
        events.append({"timestamp": datetime.now(timezone.utc).isoformat(), "kind": _event_kind(event), "event": event})
        candidate = event.get("usage")
        if isinstance(candidate, dict):
            usage.update(candidate)
        if isinstance(event.get("cost"), (int, float)):
            usage["cost_usd"] = event["cost"]
    trajectory: dict[str, Any] = {
        "schema_version": "ATIF-v1.2",
        "task_id": task_id,
        "agent": {"name": harness, "version": version},
        "model": model,
        "events": events,
        "usage": usage,
        "metadata": {"malformed_stream_lines": malformed},
    }
    destination = Path(output_path)
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_text(json.dumps(trajectory, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return trajectory
