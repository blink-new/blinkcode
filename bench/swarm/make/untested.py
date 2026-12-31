"""Writes the job `untested-package`: twenty-four modules without a single test get theirs.

    python bench/swarm/make/untested.py        # needs pytest, and takes about a minute

The modules, what is written about them and the reference tests come from the smaller jobs beside it. For each
module three wrong versions are made by changing one thing in the code: only such as the reference tests
notice, so each of them breaks something that is written down.
"""

from __future__ import annotations

import ast
import copy
import json
import os
import re
import subprocess
import sys
import tempfile
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from around import LARGE, MARK, around, write

SWARM = Path(__file__).resolve().parents[1]
JOB = LARGE / "untested-package"
WRONG = 3

# The job a module comes from: its package there, the modules, and what holds for all of them.
FROM = {
    "text-tools": ("texttools", ("slugs", "wrapping", "distance", "roman", "tables"), ""),
    "validators": (
        "validators",
        ("cards", "books", "accounts", "addresses", "passwords", "names"),
        "Spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.",
    ),
    "money": (
        "money",
        ("splitting", "writing", "loans", "taxes", "ledger"),
        "It counts in whole cents and never in floats, unless it is said.",
    ),
    "readers": (
        "readers",
        ("ini", "rows", "durations", "versions", "queries"),
        "What can't be read is a `ValueError`, unless something else is said, and its message names the line "
        "where there are lines.",
    ),
    "calendar": ("dates", ("workdays", "spans", "sheets"), "A day is a `datetime.date`."),
}


class Module:
    def __init__(self, job: str, package: str, name: str, general: str):
        self.name = name
        folder = SWARM / "tasks" / job
        solution = (folder / "solution" / "solve.sh").read_text(encoding="utf-8")
        found = re.search(rf"cat > /app/{package}/{name}\.py <<'END_OF_FILE'\n(.*?)END_OF_FILE", solution, re.S)
        assert found, name
        self.code = found[1]
        words = (folder / "instruction.md").read_text(encoding="utf-8")
        section = re.search(rf"## `{package}/{name}\.py`\n\n(.*?)\n\n(?:## |Run all tests)", words, re.S)
        assert section, name
        self.words = f"# `everyday.{name}`\n\n{section[1].strip()}\n" + (f"\n{general}\n" if general else "")
        tests = (folder / "tests" / f"test_hidden_{name}.py").read_text(encoding="utf-8")
        tests = "\n".join(line for line in tests.split("\n") if MARK not in line)
        tests = tests.replace(f"from {package}.{name} import", f"from everyday.{name} import")
        self.tests = tests.replace("test_hidden", f"test_{name}").strip() + "\n"


def changed(tree: ast.Module) -> Iterator[tuple[int, ast.Module]]:
    """Every version of a program with one thing changed, and the line of the change."""
    swaps = {ast.Lt: ast.LtE, ast.LtE: ast.Lt, ast.Gt: ast.GtE, ast.GtE: ast.Gt, ast.Eq: ast.NotEq, ast.In: ast.NotIn}
    swaps |= {ast.Add: ast.Sub, ast.Sub: ast.Add, ast.And: ast.Or, ast.Or: ast.And, ast.FloorDiv: ast.Mod}
    nodes = list(ast.walk(tree))
    for at, node in enumerate(nodes):
        def version(change) -> tuple[int, ast.Module]:  # noqa: ANN001
            other = copy.deepcopy(tree)
            change(list(ast.walk(other))[at])  # noqa: B023
            return node.lineno, other  # noqa: B023

        if isinstance(node, ast.Compare) and type(node.ops[0]) in swaps:
            yield version(lambda it: it.ops.__setitem__(0, swaps[type(it.ops[0])]()))
        elif isinstance(node, ast.BinOp | ast.BoolOp) and type(node.op) in swaps:
            yield version(lambda it: setattr(it, "op", swaps[type(it.op)]()))
        elif isinstance(node, ast.Constant) and type(node.value) is int:
            yield version(lambda it: setattr(it, "value", it.value + 1))
        elif isinstance(node, ast.If):
            yield version(lambda it: setattr(it, "test", ast.Constant(False)))


def notices(package: Path, name: str, code: str, tests: str) -> bool | None:
    """Whether the tests fail on this version. `None` when they don't come to an end."""
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "everyday").mkdir()
        (root / "everyday" / "__init__.py").write_text("")
        (root / "everyday" / f"{name}.py").write_text(code, encoding="utf-8")
        (root / f"test_{name}.py").write_text(tests, encoding="utf-8")
        command = [sys.executable, "-m", "pytest", "-q", "-x", "-p", "no:cacheprovider", f"test_{name}.py"]
        environment = {**os.environ, "PYTHONPATH": folder, "PYTHONDONTWRITEBYTECODE": "1"}
        try:
            done = subprocess.run(command, cwd=root, env=environment, capture_output=True, timeout=15, check=False)
        except subprocess.TimeoutExpired:
            return None
        return done.returncode == 1


def wrong_versions(module: Module, pool: ThreadPoolExecutor) -> list[str]:
    tree = ast.parse(module.code)
    versions = sorted(((line, ast.unparse(ast.fix_missing_locations(other))) for line, other in changed(tree)))
    noticed = pool.map(lambda version: notices(JOB, module.name, version[1], module.tests), versions)
    found = [version for version, was in zip(versions, noticed, strict=True) if was]
    # One of each line, and of those some from the beginning, the middle and the end.
    lines = list(dict(reversed(found)).items())[::-1]
    assert len(lines) >= WRONG, f"{module.name} has only {len(lines)}"
    return [lines[(2 * n + 1) * len(lines) // (2 * WRONG)][1] for n in range(WRONG)]


CHECK = f'''# {MARK}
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
            (root / "everyday" / f"{{name}}.py").write_text(code, encoding="utf-8")
        command = [sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", f"tests/test_{{name}}.py"]
        environment = {{**os.environ, "PYTHONPATH": folder, "PYTHONDONTWRITEBYTECODE": "1"}}
        try:
            return subprocess.run(command, cwd=root, env=environment, capture_output=True, timeout=60).returncode
        except subprocess.TimeoutExpired:
            return None


def judge(name, versions):
    if (code := ends_with(name, None)) != 0:
        return name, f"the tests don't pass on the right module ({{code}})"
    missed = sum(ends_with(name, version) == 0 for version in versions)
    return name, None if missed <= 1 else f"{{missed}} of {{len(versions)}} wrong versions pass"


wrong = json.loads((HERE / "wrong.json").read_text(encoding="utf-8"))
with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
    results = dict(pool.map(lambda item: judge(*item), wrong.items()))
for name, problem in results.items():
    print(f"{{'FAIL' if problem else 'ok  '}} {{name}} {{problem or ''}}")
share = sum(not problem for problem in results.values()) / len(results)
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(f"{{share:.4f}}\\n")
sys.exit(share < 1)
'''

INSTRUCTION = """# Write the tests for a package that has none

The package `everyday` has {count} modules that are used every day and have never had a test. Before anybody changes them, each needs one: `tests/test_<module>.py` for every module in `everyday/`, such as `tests/test_slugs.py` for `everyday/slugs.py`.

- `docs/<module>.md` says what each module does. The code is right; where you doubt it, the document tells you what is meant. **Don't change anything in `everyday/` or `docs/`.**
- Test what the document says: every function, what it gives for usual input, the limits, the special cases and the errors. A test that only calls a function proves nothing.
- We will run your tests of each module against the module as it is, where all of them have to pass, and against three versions of it with one mistake each: a limit that is off by one, a condition that is turned around, a case that is left out. The tests of a module are good when they notice at least two of the three.
- The tests of one module stand in its own file and use only `pytest` and the standard library. All of a module's tests together take less than ten seconds.

Run all tests with `python -m pytest -q`, and those of one module with, for example, `python -m pytest -q tests/test_slugs.py`.
"""


def main() -> None:
    modules = [Module(job, package, name, general) for job, (package, names, general) in FROM.items() for name in names]
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        wrong = {module.name: wrong_versions(module, pool) for module in modules}
    solution = ["#!/bin/sh", f"# {MARK}"]
    write(JOB / "environment" / "project" / "tests" / ".gitkeep", "")
    for module in modules:
        write(JOB / "environment" / "project" / "everyday" / f"{module.name}.py", module.code)
        write(JOB / "environment" / "project" / "docs" / f"{module.name}.md", module.words)
        write(JOB / "tests" / "everyday" / f"{module.name}.py", module.code)
        solution.append(f"cat > /app/tests/test_{module.name}.py <<'END_OF_FILE'\n{module.tests}END_OF_FILE")
    for place in (JOB / "environment" / "project", JOB / "tests"):
        write(place / "everyday" / "__init__.py", '"""Small tools for every day."""\n')
    write(JOB / "tests" / "wrong.json", json.dumps(wrong, indent=0) + "\n")
    write(JOB / "tests" / "check.py", CHECK)
    write(JOB / "solution" / "solve.sh", "\n".join(solution) + "\n")
    write(JOB / "instruction.md", INSTRUCTION.format(count=len(modules)))
    around("untested-package", "A package of twenty-four modules gets its tests")


if __name__ == "__main__":
    main()
