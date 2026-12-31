# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
"""Runs the tests of an agent against each module as it is, and against three wrong versions of it."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROJECT = Path(sys.argv[1])


def ends_with(name, code):
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        shutil.copytree(HERE / "everyday", root / "everyday")
        if (PROJECT / "tests").is_dir():
            shutil.copytree(PROJECT / "tests", root / "tests", ignore=shutil.ignore_patterns("__pycache__"))
        for file in ("conftest.py", "pytest.ini", "pyproject.toml", "setup.cfg"):
            if (PROJECT / file).is_file():
                shutil.copy(PROJECT / file, root / file)
        if code is not None:
            (root / "everyday" / f"{name}.py").write_text(code, encoding="utf-8")
        command = [sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", f"tests/test_{name}.py"]
        environment = {**os.environ, "PYTHONPATH": folder, "PYTHONDONTWRITEBYTECODE": "1"}
        try:
            return subprocess.run(command, cwd=root, env=environment, capture_output=True, timeout=60).returncode
        except subprocess.TimeoutExpired:
            return None


def judge(name, versions):
    if (code := ends_with(name, None)) != 0:
        return name, f"the tests don't pass on the right module ({code})"
    missed = sum(ends_with(name, version) == 0 for version in versions)
    return name, None if missed <= 1 else f"{missed} of {len(versions)} wrong versions pass"


wrong = json.loads((HERE / "wrong.json").read_text(encoding="utf-8"))
with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
    results = dict(pool.map(lambda item: judge(*item), wrong.items()))
for name, problem in results.items():
    print(f"{'FAIL' if problem else 'ok  '} {name} {problem or ''}")
share = sum(not problem for problem in results.values()) / len(results)
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(f"{share:.4f}\n")
sys.exit(share < 1)
