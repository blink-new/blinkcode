"""Compare one Blink Code switch with its baseline without pooling rival arms."""

from __future__ import annotations

import argparse
import json
from collections import defaultdict
from pathlib import Path
from typing import Any


def _rows(folder: Path) -> dict[str, dict[str, Any]]:
    grouped: dict[str, list[dict[str, Any]]] = defaultdict(list)
    for line in (folder / "trials.jsonl").read_text(encoding="utf-8").splitlines():
        row = json.loads(line)
        if row.get("event") == "ended" and row.get("arm") == "blinkcode":
            grouped[str(row["key"])].append(row)
    # Provider and machine retries are one trial. The last ended row is the
    # verdict that the normal analysis uses.
    return {key: sorted(rows, key=lambda row: row.get("attempt", 0))[-1] for key, rows in grouped.items()}


def _metric(row: dict[str, Any], name: str) -> float | None:
    value = row.get(name)
    return float(value) if isinstance(value, (int, float)) else None


def compare(baseline: Path, variant: Path) -> dict[str, Any]:
    base_design = json.loads((baseline / "run.json").read_text(encoding="utf-8"))
    variant_design = json.loads((variant / "run.json").read_text(encoding="utf-8"))
    if base_design.get("set") != variant_design.get("set"):
        raise ValueError("baseline and variant use different sets")
    if base_design.get("model") != variant_design.get("model") or base_design.get(
        "effort"
    ) != variant_design.get("effort"):
        raise ValueError("baseline and variant use different model or effort")
    if base_design.get("tasks") != variant_design.get("tasks") or base_design.get(
        "repeats"
    ) != variant_design.get("repeats"):
        raise ValueError("baseline and variant use different tasks or repeats")
    base = _rows(baseline)
    other = _rows(variant)
    common = sorted(set(base) & set(other))
    scored = [
        (base[key], other[key])
        for key in common
        if _metric(base[key], "score") is not None and _metric(other[key], "score") is not None
    ]
    if not scored:
        raise ValueError("the two runs have no paired scored Blink Code trials")

    def mean(rows: list[dict[str, Any]], name: str) -> float | None:
        values = [value for row in rows if (value := _metric(row, name)) is not None]
        return sum(values) / len(values) if values else None

    base_rows = [pair[0] for pair in scored]
    variant_rows = [pair[1] for pair in scored]
    base_score, variant_score = mean(base_rows, "score"), mean(variant_rows, "score")
    base_cost, variant_cost = mean(base_rows, "cost_usd"), mean(variant_rows, "cost_usd")
    base_time, variant_time = mean(base_rows, "agent_seconds"), mean(variant_rows, "agent_seconds")
    base_cache = mean(base_rows, "cache_read_input_tokens")
    if base_cache is None:
        base_cache = mean(base_rows, "cached_tokens")
    variant_cache = mean(variant_rows, "cache_read_input_tokens")
    if variant_cache is None:
        variant_cache = mean(variant_rows, "cached_tokens")

    def metric_delta(name: str) -> tuple[float | None, float | None, float | None]:
        before, after = mean(base_rows, name), mean(variant_rows, name)
        return before, after, None if before is None or after is None else after - before

    def count(rows: list[dict[str, Any]], name: str) -> int:
        return sum(bool(row.get(name)) for row in rows)

    result = {
        "baseline": base_design.get("ablation", "baseline"),
        "variant": variant_design.get("ablation", "unknown"),
        "set": base_design["set"],
        "model": base_design["model"],
        "effort": base_design["effort"],
        "paired_trials": len(scored),
        "unpaired_trials": len(set(base) ^ set(other)),
        "baseline_solved": base_score,
        "variant_solved": variant_score,
        "solve_delta_variant_minus_baseline": variant_score - base_score,
        "baseline_seconds": base_time,
        "variant_seconds": variant_time,
        "seconds_delta_variant_minus_baseline": None
        if base_time is None or variant_time is None
        else variant_time - base_time,
        "baseline_dollars": base_cost,
        "variant_dollars": variant_cost,
        "dollars_delta_variant_minus_baseline": None
        if base_cost is None or variant_cost is None
        else variant_cost - base_cost,
        "baseline_reviewed": count(base_rows, "receipt_reviewed"),
        "variant_reviewed": count(variant_rows, "receipt_reviewed"),
        "baseline_not_reviewed": count(base_rows, "receipt_not_reviewed"),
        "variant_not_reviewed": count(variant_rows, "receipt_not_reviewed"),
        "baseline_cache_read_input_tokens": base_cache,
        "variant_cache_read_input_tokens": variant_cache,
    }
    for name in ("calls", "edits_per_answer", "read_calls", "sed_n_calls"):
        before, after, delta = metric_delta(name)
        result[f"baseline_{name}"] = before
        result[f"variant_{name}"] = after
        result[f"{name}_delta_variant_minus_baseline"] = delta
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--variant", type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(compare(args.baseline, args.variant), indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
