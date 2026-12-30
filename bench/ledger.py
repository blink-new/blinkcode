"""Append-only reservation ledger that prevents accidental paid reruns."""
from __future__ import annotations

import json
import os
import threading
from datetime import datetime, timezone
from pathlib import Path
from typing import Any


class Ledger:
    def __init__(self, path: str | Path):
        self.path = Path(path)
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._lock = threading.Lock()
        self.rows = self._read()

    def _read(self) -> dict[str, dict[str, Any]]:
        rows: dict[str, dict[str, Any]] = {}
        if not self.path.exists():
            return rows
        for line in self.path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            row = json.loads(line)
            rows[str(row["key"])] = row
        return rows

    def _append(self, row: dict[str, Any]) -> None:
        with self._lock:
            with self.path.open("a", encoding="utf-8") as handle:
                handle.write(json.dumps(row, sort_keys=True) + "\n")
                handle.flush()
                os.fsync(handle.fileno())
            self.rows[str(row["key"])] = row

    def reserve(self, key: str, metadata: dict[str, Any]) -> bool:
        """Reserve once. Existing keys, including abandoned ones, never rerun."""
        existing = self.rows.get(key)
        if existing is not None:
            return False
        self._append({"key": key, "state": "running", "at": datetime.now(timezone.utc).isoformat(), **metadata})
        return True

    def finish(self, key: str, *, state: str, result_file: str | None = None, error: str | None = None) -> None:
        if state not in {"completed", "failed", "infrastructure_failure", "abandoned"}:
            raise ValueError(f"invalid ledger state {state}")
        row = {"key": key, "state": state, "at": datetime.now(timezone.utc).isoformat()}
        if result_file is not None:
            row["result_file"] = result_file
        if error is not None:
            row["error"] = error
        self._append(row)

    def state(self, key: str) -> str | None:
        row = self.rows.get(key)
        return None if row is None else str(row["state"])
