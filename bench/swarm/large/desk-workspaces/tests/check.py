# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
"""Runs the hidden tests of each part by themselves, so that a broken part hides no other one."""

import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE, PROJECT = Path(__file__).resolve().parent, Path(sys.argv[1])
FILES = sorted(HERE.glob("test_hidden_*.py"))


def fails(file):
    command = [sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", "-c", os.devnull]
    environment = {**os.environ, "PYTHONPATH": str(PROJECT), "PYTHONDONTWRITEBYTECODE": "1"}
    done = subprocess.run(
        [*command, f"--rootdir={HERE}", str(file)], cwd=PROJECT, env=environment, capture_output=True, text=True, timeout=120
    )
    return done.stdout[-1500:] if done.returncode else ""


with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
    results = list(zip(FILES, pool.map(fails, FILES)))
for file, problem in results:
    print(f"{'FAIL' if problem else 'ok  '} {file.stem.removeprefix('test_hidden_')}\n{problem}".rstrip())
share = sum(not problem for _, problem in results) / len(results)
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(f"{share:.4f}\n")
sys.exit(share < 1)
