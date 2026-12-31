"""What every large job needs around it: a container, and a check that says how much of it is right."""

from __future__ import annotations

from pathlib import Path

LARGE = Path(__file__).resolve().parents[1] / "large"
MARK = "benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11"

TASK = """schema_version = "1.1"

[task]
name = "swarm/{name}"
description = "{about}"

[agent]
timeout_sec = 3600.0

[verifier]
timeout_sec = 300.0

[environment]
build_timeout_sec = 900.0
cpus = 4
memory_mb = 8192
storage_mb = 10240
network_mode = "no-network"
"""

DOCKERFILE = """FROM python:3.13-slim-bookworm
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends git >/dev/null \\
 && pip install -q --no-cache-dir pytest==8.4.2{more}
COPY project /app
WORKDIR /app
RUN git init -q && git add {folders} && git -c user.name=dev -c user.email=dev@localhost commit -q -m 'start'
"""

#: The share of the parts that are right, because nearly all of a large job is something else than none.
TEST = f"""#!/bin/sh
# {MARK}
cd /app || exit 1
export PYTHONPATH=/app PYTHONDONTWRITEBYTECODE=1
python /tests/check.py /app /logs/verifier/reward.txt
"""


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def around(name: str, about: str, more: str = "") -> None:
    job = LARGE / name
    folders = sorted(folder.name for folder in (job / "environment" / "project").iterdir())
    write(job / "task.toml", TASK.format(name=name, about=about))
    write(job / "environment" / "Dockerfile", DOCKERFILE.format(folders=" ".join(folders), more=f" {more}" if more else ""))
    write(job / "tests" / "test.sh", TEST)
