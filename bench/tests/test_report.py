"""The document says what the result file holds: empty cells stay empty, and say why."""

from __future__ import annotations

import json

from blinkcode_bench import report


def result(**programs):
    return {
        "measured_at": "2026-01-02T03:04:05+00:00",
        "commit": "abcdef0123",
        "repeats": 3,
        "machine": {
            "cores": 4, "cpu": "X", "memory_gb": 8, "kernel": "6", "docker": "29", "virtual_machine": "kvm",
        },
        "programs": programs,
    }  # fmt: skip


def program(label, samples, **more):
    return {
        "label": label,
        "version": "1",
        "download_bytes": None,
        "samples": samples,
        "summary": {},
        **more,
    }


def test_an_empty_cell_stays_empty_and_the_reason_is_printed_once():
    lost = [{"problem": "it ended during start"}] * 2
    ran = {
        "version_ms": {"median": 12.3, "low": 11.0, "high": 20.0, "runs": 3},
        "enters": {"median": 2, "low": 1, "high": 3, "runs": 3},
    }
    text = "\n".join(
        report.speed_section(
            result(
                a=program("A", [*lost, {"version_ms": 1.0}]),
                b=program("B", [], summary=ran, download_bytes=5_400_000),
            ),
            {"A": "It is young."},
        )
    )
    assert "| `--version`, ms | — | **12** (11 to 20) |" in text
    assert "| Memory after start, MB | — | — |" in text
    assert "| Download for 64-bit Linux, MB | — | 5 |" in text
    assert text.count("it ended during start") == 1
    assert "**A:** It is young." in text
    assert "**B** ignored Enter right after start, up to 2 times" in text and "**A** ignored" not in text
    assert "**A, 2 of 3 runs incomplete:**" in text


def test_the_newest_result_is_the_one_measured_last_whatever_its_name(tmp_path):
    for name, hour in (("2026-01-02.json", "03"), ("2026-01-02-b.json", "09"), ("2026-01-01.json", "23")):
        day = name[:10]
        (tmp_path / name).write_text(json.dumps({"measured_at": f"{day}T{hour}:00:00+00:00"}))
    assert report.newest_speed_result(tmp_path).name == "2026-01-02-b.json"


def test_the_page_begins_with_the_version_that_was_measured():
    measured = {"measured_at": "2026-01-02T03:00:00+00:00", "programs": {"blinkcode": {"version": "0.1.2"}}}
    first = report.measured_version(measured)
    assert "is that of 0.1.2, measured on 2026-01-02" in first
    assert report.measured_version({**measured, "programs": {}}) == ""
    assert "**The speed of Blink Code on this page is that of" in report.document().split("\n\n")[1]


def test_the_document_is_made_from_the_newest_result():
    assert report.DOCUMENT.read_text() == report.document()
