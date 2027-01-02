"""Writes docs/benchmarks.md from the result files, so that no number in it is typed by hand.

python -m blinkcode_bench.report          # write it
python -m blinkcode_bench.report --check  # fail if it is out of date
"""

from __future__ import annotations

import argparse
import json
import sys
import tomllib
from collections import Counter
from collections.abc import Mapping
from pathlib import Path
from typing import Any

from . import solved

BENCH = Path(__file__).resolve().parents[2]
RESULTS = BENCH / "results"
DOCUMENT = BENCH.parent / "docs" / "benchmarks.md"
TEMPLATE = Path(__file__).with_name("benchmarks.template.md")

EMPTY = "—"

#: Name in the result file, what the reader is told, unit, digits.
SPEED_ROWS = (
    ("prompt_takes_key_ms", "Start until the prompt takes a key", "ms", 0),
    ("first_request_after_ms", "From Enter to the first request, right after start", "ms", 0),
    ("version_ms", "`--version`", "ms", 0),
    ("memory_after_start_mb", "Memory after start", "MB", 0),
    ("memory_after_calls_mb", "Memory after 24 tool calls", "MB", 0),
    ("stream_cpu_percent", "CPU while 1,000 tokens a second stream in", "% of a core", 0),
    ("shown_after_ms", "From a word sent to the word on the screen, in that stream", "ms", 0),
    ("idle_cpu_percent", "CPU while idle", "% of a core", 1),
    ("idle_bytes_per_minute", "Written to the terminal while idle", "bytes a minute", 0),
    ("step_ms", "From a tool call to the next request, `cat` included", "ms", 0),
    ("tokens_in_an_empty_folder", "Tokens sent before your first word, in an empty folder", "", 0),
    ("tokens_before_first_word", "The same in a small project", "", 0),
)


def newest_speed_result(folder: Path = RESULTS / "speed") -> Path | None:
    """By the time inside the file: a second run of the same day has any name."""
    return max(
        folder.glob("*.json"), key=lambda file: json.loads(file.read_text())["measured_at"], default=None
    )


def _cell(program: dict[str, Any], name: str, digits: int) -> str:
    found = program.get("summary", {}).get(name)
    if not found:
        return EMPTY
    middle, low, high = (f"{found[key]:,.{digits}f}" for key in ("median", "low", "high"))
    return middle if low == high else f"**{middle}** ({low} to {high})"


def _row(cells: list[str]) -> str:
    return f"| {' | '.join(cells)} |"


def _notes() -> dict[str, str]:
    listed = tomllib.loads((BENCH / "harnesses" / "programs.toml").read_text())
    return {entry["label"]: entry["note"] for entry in listed.values() if "note" in entry}


def measured_version(result: dict[str, Any]) -> str:
    """The first line of the page: a program that grows has other numbers than it had when it was measured."""
    ours = result["programs"].get("blinkcode")
    if not ours:
        return ""
    day = result["measured_at"][:10]
    return (
        f"**The speed of Blink Code on this page is that of {ours['version']}, measured on {day}.** "
        "Later versions have other numbers.\n\n"
    )


def speed_section(result: dict[str, Any], notes: Mapping[str, str]) -> list[str]:
    programs = list(result["programs"].values())
    machine = result["machine"]
    lines = [
        f"Measured on {result['measured_at'][:10]} at commit `{result['commit'][:7]}`: "
        f"{result['repeats']} rounds, each run in a new container without a login. "
        "Each cell is the median, with the lowest and the highest run.",
        "",
        _row(["", *(f"{program['label']}<br>{program['version']}" for program in programs)]),
        _row(["---", *("---:" for _ in programs)]),
    ]
    for name, label, unit, digits in SPEED_ROWS:
        title = f"{label}, {unit}" if unit else label
        lines.append(_row([title, *(_cell(program, name, digits) for program in programs)]))
    sizes = [
        f"{program['download_bytes'] / 1e6:,.0f}" if program["download_bytes"] else EMPTY
        for program in programs
    ]
    lines += [_row(["Download for 64-bit Linux, MB", *sizes]), ""]
    for program in programs:
        if note := notes.get(program["label"]):
            lines += [f"**{program['label']}:** {note}", ""]
        if (enters := program["summary"].get("enters")) and enters["high"] > 1:
            lines += [
                f"**{program['label']}** ignored Enter right after start, up to {enters['high'] - 1:.0f} "
                "times in a run. The words stayed in the prompt until it was pressed again.",
                "",
            ]
        reasons = Counter(sample["problem"] for sample in program["samples"] if "problem" in sample)
        for reason, times in reasons.items():
            runs = f"{times} of {len(program['samples'])} runs"
            lines += [f"**{program['label']}, {runs} incomplete:** {reason}", ""]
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
    text = TEMPLATE.read_text().replace("{solved}", solved.document(RESULTS / "runs"))
    newest = newest_speed_result()
    if newest is None:
        return text.replace("{measured}", "").replace("{speed}", "**Not measured yet.**")
    result = json.loads(newest.read_text())
    parts = {
        "{measured}": measured_version(result),
        "{speed}": "\n".join(speed_section(result, _notes())),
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
    parser.add_argument("--add", type=Path, help="first take in the folder of a finished run")
    options = parser.parse_args()
    if options.add:
        print(solved.add(options.add, RESULTS / "runs"))
    if options.check:
        if not DOCUMENT.exists() or DOCUMENT.read_text() != document():
            sys.exit(
                "docs/benchmarks.md is out of date: run `uv run python -m blinkcode_bench.report` in bench/"
            )
        return
    DOCUMENT.write_text(document())
    print(DOCUMENT)


if __name__ == "__main__":
    main()
