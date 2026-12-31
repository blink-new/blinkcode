"""Blink Code itself: the static program that is measured, built from this checkout until a release."""

from __future__ import annotations

import dataclasses
import hashlib
import subprocess
from collections.abc import Iterable
from pathlib import Path

from .harbor_job import BENCH, Arm

TARGET = "x86_64-unknown-linux-musl"


def build() -> Path:
    """The release build, which runs in any Linux container."""
    root = BENCH.parent
    subprocess.run(["rustup", "target", "add", TARGET], cwd=root, check=True)
    command = ["cargo", "build", "--release", "--locked", "--bin", "blinkcode", "--target", TARGET]
    subprocess.run(command, cwd=root, check=True)
    return root / "target" / TARGET / "release" / "blinkcode"


def with_program(
    arms: Iterable[Arm],
    program: Path | None,
    *,
    settings: dict[str, object] | None = None,
    measure: str | None = None,
    max_budget_usd: float | None = None,
) -> list[Arm]:
    """Gives our own arm its program and one registered benchmark ablation."""
    ready = []
    for arm in arms:
        if arm.key == "blinkcode":
            file = (program or build()).resolve()
            found = {"binary": str(file), "sha256": hashlib.sha256(file.read_bytes()).hexdigest()}
            extra = dict(found)
            if settings:
                extra["settings"] = settings
            if measure:
                extra["measure"] = measure
            if max_budget_usd is not None:
                extra["max_budget_usd"] = max_budget_usd
            arm = dataclasses.replace(arm, kwargs={**arm.kwargs, **extra})
        ready.append(arm)
    return ready
