"""Writes docs/benchmarks.md from the result files, so that no number in it is typed by hand.

python -m blinkcode_bench.report          # write it
python -m blinkcode_bench.report --check  # fail if it is out of date
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

BENCH = Path(__file__).resolve().parents[2]
RESULTS = BENCH / "results"
DOCUMENT = BENCH.parent / "docs" / "benchmarks.md"
TEMPLATE = Path(__file__).with_name("benchmarks.template.md")

EMPTY = "—"

#: Name in the result file, what the reader is told, unit, digits.
SPEED_ROWS = (
    ("prompt_takes_key_ms", "Start until the prompt takes a key", "ms", 0),
    ("version_ms", "`--version`", "ms", 0),
    ("memory_after_start_mb", "Memory after start", "MB", 0),
    ("memory_after_calls_mb", "Memory after 24 tool calls", "MB", 0),
    ("stream_cpu_percent", "CPU while 1,000 tokens a second stream in", "% of a core", 0),
    ("idle_cpu_percent", "CPU while idle", "% of a core", 1),
    ("idle_bytes_per_minute", "Written to the terminal while idle", "bytes a minute", 0),
    ("step_ms", "From a tool call to the next request, `cat` included", "ms", 0),
    ("tokens_before_first_word", "Tokens sent before your first word", "", 0),
)


def newest_speed_result() -> Path | None:
    return max((RESULTS / "speed").glob("*.json"), default=None)


def _cell(program: dict[str, Any], name: str, digits: int) -> str:
    found = program.get("summary", {}).get(name)
    if not found:
        return EMPTY
    middle, low, high = (f"{found[key]:,.{digits}f}" for key in ("median", "low", "high"))
    return middle if low == high else f"**{middle}** ({low} to {high})"


def _row(cells: list[str]) -> str:
    return f"| {' | '.join(cells)} |"


def _version(program: dict[str, Any]) -> str:
    return program.get("version") or "not built yet"


def speed_section(result: dict[str, Any]) -> list[str]:
    programs = list(result["programs"].values())
    machine = result["machine"]
    lines = [
        f"Measured on {result['measured_at'][:10]} at commit `{result['commit'][:7]}`: "
        f"{result['repeats']} rounds, each run in a new container without a login. "
        "Each cell is the median, with the lowest and the highest run.",
        "",
        _row(["", *(f"{program['label']}<br>{_version(program)}" for program in programs)]),
        _row(["---", *("---:" for _ in programs)]),
    ]
    for name, label, unit, digits in SPEED_ROWS:
        title = f"{label}, {unit}" if unit else label
        lines.append(_row([title, *(_cell(program, name, digits) for program in programs)]))
    sizes = [
        f"{program['download_bytes'] / 1e6:,.0f}" if "download_bytes" in program else EMPTY
        for program in programs
    ]
    lines += [_row(["Download for 64-bit Linux, MB", *sizes]), ""]
    for program in programs:
        if reason := program.get("not_there"):
            lines += [f"**{program['label']}: not measured yet.** {reason}", ""]
        if note := program.get("note"):
            lines += [f"**{program['label']}:** {note}", ""]
        problems = [s for s in program.get("samples", []) if "problem" in s]
        if problems:
            lines += [
                f"**{program['label']}:** {len(problems)} of {len(program['samples'])} runs gave no number. "
                f"First reason: {problems[0]['problem']}.",
                "",
            ]
    virtual = (
        ""
        if machine["virtual_machine"] == "none"
        else f" in a virtual machine ({machine['virtual_machine']})"
    )
    lines += [
        f"**Machine:** {machine['cores']} cores of {machine['cpu']}, {machine['memory_gb']} GB memory, "
        f"Linux {machine['kernel']}{virtual}, Docker {machine['docker']}. "
        "Compare the columns with each other; another machine gives other numbers.",
    ]
    return lines


def document() -> str:
    text = TEMPLATE.read_text()
    newest = newest_speed_result()
    if newest is None:
        return text.replace("{speed}", "**Not measured yet.**")
    result = json.loads(newest.read_text())
    parts = {
        "{speed}": "\n".join(speed_section(result)),
        "{source}": f"[`bench/results/speed/{newest.name}`](../bench/results/speed/{newest.name})",
        "{idle}": f"{result['idle_seconds']:g}",
        "{tokenizer}": f"`{result['tokenizer']}`",
    }
    for name, value in parts.items():
        text = text.replace(name, value)
    return text


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--check", action="store_true", help="only say whether the document is up to date")
    if parser.parse_args().check:
        if not DOCUMENT.exists() or DOCUMENT.read_text() != document():
            sys.exit(
                "docs/benchmarks.md is out of date: run `uv run python -m blinkcode_bench.report` in bench/"
            )
        return
    DOCUMENT.write_text(document())
    print(DOCUMENT)


if __name__ == "__main__":
    main()
