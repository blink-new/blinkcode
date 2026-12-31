"""Blink Code itself: the static program that is measured, built from this checkout until a release."""

from __future__ import annotations

import dataclasses
import hashlib
import subprocess
from collections.abc import Iterable
from pathlib import Path

from .harbor_job import BENCH, Arm

TARGET = "x86_64-unknown-linux-musl"
#: The adapter of our own arm, and of each variant of it.
OURS = "blinkcode_bench.blinkcode_agent:"


def build() -> Path:
    """The release build, which runs in any Linux container."""
    root = BENCH.parent
    subprocess.run(["rustup", "target", "add", TARGET], cwd=root, check=True)
    command = ["cargo", "build", "--release", "--locked", "--bin", "blinkcode", "--target", TARGET]
    subprocess.run(command, cwd=root, check=True)
    return root / "target" / TARGET / "release" / "blinkcode"


def with_program(arms: Iterable[Arm], program: Path | None) -> list[Arm]:
    """Gives our own arms their program, by its hash. A run with another program is another run."""
    ready = []
    file = None
    for arm in arms:
        if arm.agent.startswith(OURS):
            # Built once: a variant is the same program with other words.
            file = file or (program or build()).resolve()
            found = {"binary": str(file), "sha256": hashlib.sha256(file.read_bytes()).hexdigest()}
            arm = dataclasses.replace(arm, kwargs={**arm.kwargs, **found})
        ready.append(arm)
    return ready
