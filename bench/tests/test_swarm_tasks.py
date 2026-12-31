"""Every job can be solved, none is solved already, and nothing in it tells an agent of the checks."""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from blinkcode_bench import swarm_tasks
from blinkcode_bench.sets import Refused

FOLDERS = sorted(folder for folder in swarm_tasks.FOLDER.iterdir() if folder.is_dir())
LARGE = sorted(folder for folder in swarm_tasks.LARGE.iterdir() if folder.is_dir())
MARK = "benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11"


def _run(command: list[str], folder: Path) -> str:
    environment = {**os.environ, "PYTHONPATH": str(folder), "PYTHONDONTWRITEBYTECODE": "1", "NO_COLOR": "1"}
    done = subprocess.run(
        command, cwd=folder, env=environment, capture_output=True, text=True, timeout=120, check=False
    )
    return done.stdout + done.stderr


def _outcome(folder: Path, checks: list[Path]) -> tuple[int, int, str]:
    """How many of these checks pass and fail for a project."""
    if checks[0].suffix == ".py":
        plain = ["-q", "-p", "no:cacheprovider", "-c", os.devnull, f"--rootdir={checks[0].parent}"]
        said = _run([sys.executable, "-m", "pytest", *plain, *map(str, checks)], folder)
        counts = {word: int(count) for count, word in re.findall(r"(\d+) (passed|failed)", said)}
        return counts.get("passed", 0), counts.get("failed", 0), said
    said = _run(["node", "--test", "--test-reporter=tap", *map(str, checks)], folder)
    passed, failed = (
        int(re.findall(rf"^# {word} (\d+)", said, re.MULTILINE)[-1]) for word in ("pass", "fail")
    )
    return passed, failed, said


def _place(task: Path, target: Path, solved: bool) -> tuple[Path, list[Path]]:
    """The project as an agent finds it, or as the solution leaves it, and the hidden checks for it."""
    project = target / "app"
    shutil.copytree(task / "environment" / "project", project)

    def here(file: Path, to: Path) -> Path:
        to.write_text(file.read_text(encoding="utf-8").replace("/app/", f"{project}/"), encoding="utf-8")
        return to

    if solved:
        subprocess.run(["sh", str(here(task / "solution" / "solve.sh", target / "solve.sh"))], check=True)
    (target / "checks").mkdir()
    files = [file for file in sorted((task / "tests").iterdir()) if file.is_file() and file.name != "test.sh"]
    return project, [here(file, target / "checks" / file.name) for file in files]


def _prove(task: Path, target: Path) -> str | None:
    project, checks = _place(task, target / "start", solved=False)
    passed, failed, said = _outcome(project, checks)
    if (passed, failed) != (0, len(checks)):
        return f"{task.name} has a part that is done already: {passed} pass, {failed} fail\n{said[-3000:]}"
    project, checks = _place(task, target / "done", solved=True)
    passed, failed, said = _outcome(project, checks)
    if (passed, failed) != (len(checks), 0):
        return f"the solution of {task.name} fails\n{said[-3000:]}"
    shown = sorted(file for file in (project / "tests").iterdir() if file.is_file())
    passed, failed, said = _outcome(project, shown)
    if (passed, failed) != (len(checks), 0):
        return f"the solution of {task.name} fails the tests an agent sees\n{said[-3000:]}"
    return None


@pytest.mark.skipif(os.name == "nt", reason="the solutions are shell scripts for a Linux container")
def test_every_part_has_to_be_done_and_can_be(tmp_path: Path):
    assert shutil.which("node"), "a third of the jobs is checked with Node"
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        problems = list(pool.map(lambda task: _prove(task, tmp_path / task.name), FOLDERS))
    assert not (found := [problem for problem in problems if problem]), "\n\n".join(found)


def test_there_are_thirty_jobs_that_can_be_split():
    assert len(FOLDERS) == 30
    for task in FOLDERS:
        parts = [file for file in (task / "tests").iterdir() if file.name != "test.sh"]
        assert 5 <= len(parts) <= 8, f"{task.name} has {len(parts)} parts"


@pytest.mark.skipif(os.name == "nt", reason="the solutions are shell scripts for a Linux container")
@pytest.mark.parametrize("task", LARGE, ids=lambda task: task.name)
def test_a_large_job_is_open_at_the_start_and_solved_by_its_solution(task: Path, tmp_path: Path):
    def share(project: Path) -> float:
        said = _run(
            [sys.executable, str(task / "tests" / "check.py"), str(project), str(tmp_path / "share")], project
        )
        assert (tmp_path / "share").exists(), said
        return float((tmp_path / "share").read_text(encoding="utf-8"))

    start, _ = _place(task, tmp_path / "start", solved=False)
    done, _ = _place(task, tmp_path / "done", solved=True)
    assert (share(start), share(done)) == (0, 1)
    said = _run([sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", "tests"], done)
    assert " passed" in said and "failed" not in said, said[-2000:]


def test_nothing_an_agent_sees_tells_of_the_checks():
    words = re.compile(
        r"blink ?code|swarm|benchmark|canary|grader|reward|/tests/|hidden (?:test|check)", re.IGNORECASE
    )
    for task in [*FOLDERS, *LARGE]:
        seen = [
            task / "instruction.md",
            *(file for file in (task / "environment").rglob("*") if file.is_file()),
        ]
        for file in seen:
            assert not (found := words.search(file.read_text(encoding="utf-8"))), f"{file} says {found[0]!r}"


def test_every_check_says_what_it_is():
    for task in LARGE:
        for file in (task / "tests" / "check.py", task / "tests" / "test.sh", task / "solution" / "solve.sh"):
            assert MARK in "".join(file.read_text(encoding="utf-8").splitlines()[:2]), file
    for task in FOLDERS:
        for file in [*(task / "tests").iterdir(), *(task / "solution").iterdir()]:
            assert MARK in "".join(file.read_text(encoding="utf-8").splitlines()[:2]), file


def test_every_container_is_closed_and_has_what_the_checks_need():
    for task in [*FOLDERS, *LARGE]:
        assert 'network_mode = "no-network"' in (task / "task.toml").read_text(encoding="utf-8")
        image = (task / "environment" / "Dockerfile").read_text(encoding="utf-8")
        assert "git" in image and ("pytest==" in image or "node:24" in image)


def test_a_changed_task_is_not_run(monkeypatch: pytest.MonkeyPatch, tmp_path: Path):
    assert len(swarm_tasks.tasks()) == len(FOLDERS) + len(LARGE), "the list names every task as it is"
    listed = tmp_path / "tasks.json"
    text = swarm_tasks.LIST.read_text(encoding="utf-8")
    monkeypatch.setattr(swarm_tasks, "LIST", listed)
    listed.write_text(text.replace("sha256:", "sha256:0", 1), encoding="utf-8")
    with pytest.raises(Refused, match=FOLDERS[0].name):
        swarm_tasks.tasks()
    listed.write_text("{}", encoding="utf-8")
    with pytest.raises(Refused, match="caches"):
        swarm_tasks.tasks()
