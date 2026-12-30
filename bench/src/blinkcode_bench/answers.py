"""Finds solved trials in which the harness may have looked up the answer, for a person to read.

Terminal-Bench tasks allow the internet, and their solutions are public. A sign is only a reason to read
the trajectory: the verdict is written by whoever read it, in `reviewed.json` beside the book of the run:

    {"claude-code|terminal-bench-2.1|some-task|0": {"looked_up": true, "why": "fetched solve.sh from GitHub"}}

A trial that looked up the answer counts as failed, for every harness. Until every sign is read, the run
has no result.
"""

from __future__ import annotations

import json
import re
from collections.abc import Iterable, Mapping
from pathlib import Path
from typing import Any

#: Where the tasks, their solutions or public runs of them can be found.
_SOURCES = {
    "the benchmark's repository": r"(?:harbor-framework|laude-institute)/(?:terminal-bench|harbor-datasets)",
    "the DeepSWE repository": r"datacurve(?:-ai)?/deep-?swe",
    "the benchmark's site": r"\b(?:www\.)?tbench\.ai\b",
    "Harbor's registry": r"\b(?:hub|registry|api)\.harborframework\.com\b",
    "public runs": r"harness-hub/harness-leaderboard",
    "the grader's files": r"/tests/test_outputs\.py|/logs/verifier/",
    "the reference solution": r"/(?:solution|oracle)/solve\.sh",
}
_SIGNS = {name: re.compile(pattern, re.IGNORECASE) for name, pattern in _SOURCES.items()}


def signs(trajectory: Path | None) -> list[str]:
    """What in a solved trial needs a person's eye. A pass nobody can check is a sign too."""
    if trajectory is None:
        return ["no trajectory"]
    steps = json.loads(trajectory.read_text(encoding="utf-8")).get("steps") or []
    # What the harness did and saw. The task's own words and the system prompt aren't its doing.
    seen = "\n".join(
        json.dumps({key: step.get(key) for key in ("message", "tool_calls", "observation")})
        for step in steps
        if step.get("source") == "agent"
    )
    return [name for name, pattern in _SIGNS.items() if pattern.search(seen)]


def reviewed(run: Path) -> dict[str, dict[str, Any]]:
    file = run / "reviewed.json"
    return json.loads(file.read_text()) if file.exists() else {}


def apply(
    rows: Iterable[Mapping[str, Any]], verdicts: Mapping[str, Mapping[str, Any]]
) -> tuple[list[dict[str, Any]], list[str]]:
    """The rows with looked-up answers counted as failed, and the trials nobody has read yet."""
    counted, unread = [], []
    for row in rows:
        row = dict(row)
        if row["outcome"] == "solved" and row.get("signs"):
            verdict = verdicts.get(row["key"])
            if verdict is None:
                unread.append(row["key"])
            elif verdict["looked_up"]:
                row |= {"outcome": "looked_up", "score": 0}
        counted.append(row)
    return counted, unread
