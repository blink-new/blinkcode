# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
"""Whether the hints of each module are there, exact, and all that was changed."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE, PROJECT = Path(__file__).resolve().parent, Path(sys.argv[1])
WAYS_OUT = re.compile(r"\bAny\b|\bcast\b|type:\s*ignore|#\s*mypy:|\bTYPE_CHECKING\b|no_type_check")


def run(command, folder):
    environment = {**os.environ, "PYTHONPATH": str(folder), "PYTHONDONTWRITEBYTECODE": "1", "NO_COLOR": "1"}
    done = subprocess.run(command, cwd=folder, env=environment, capture_output=True, text=True, timeout=200)
    return done.returncode, done.stdout + done.stderr


def problem_of(name, right, wrong):
    module = PROJECT / "workshop" / f"{name}.py"
    if not module.is_file():
        return "it is gone"
    if found := WAYS_OUT.search(module.read_text(encoding="utf-8")):
        return f"it goes around the hints with {found[0]!r}"
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "workshop").mkdir()
        (root / "workshop" / "__init__.py").write_text("")
        shutil.copy(module, root / "workshop" / f"{name}.py")
        shutil.copy(HERE / "behaviour" / f"test_{name}.py", root / f"test_{name}.py")
        code, said = run([sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", f"test_{name}.py"], root)
        if code:
            return "it does something else than before: " + said[-300:]
        head = f"from workshop.{name} import *\n"
        (root / "right.py").write_text(head + right, encoding="utf-8")
        if "date" in wrong:
            head += "from datetime import date, datetime\n"
        (root / "wrong.py").write_text(head + wrong, encoding="utf-8")
        mypy = [sys.executable, "-m", "mypy", "--strict", "--no-error-summary", "--hide-error-context", "--no-pretty"]
        code, said = run([*mypy, f"workshop/{name}.py", "right.py"], root)
        if code:
            return "strict checking finds: " + said[:400]
        _, said = run([*mypy, "wrong.py"], root)
        noticed = {int(line) for line in re.findall(r"^wrong\.py:(\d+): error", said, re.M)}
        first = head.count("\n") + 1
        missed = [line for at, line in enumerate(wrong.splitlines(), first) if line and at not in noticed]
        return f"this is wrong and nobody notices: {missed}" if missed else None


uses = json.loads((HERE / "uses.json").read_text(encoding="utf-8"))
with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
    results = dict(zip(uses, pool.map(lambda item: problem_of(item[0], *item[1]), uses.items())))
for name, problem in results.items():
    print(f"{'FAIL' if problem else 'ok  '} {name} {problem or ''}".rstrip().replace("\n", " | "))
share = sum(not problem for problem in results.values()) / len(results)
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(f"{share:.4f}\n")
sys.exit(share < 1)
