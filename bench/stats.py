"""Paired task statistics and the section 8.6 claim gate."""
from __future__ import annotations

import hashlib
import json
import random
from collections import defaultdict
from pathlib import Path
from typing import Any


def load_results(directory: str | Path) -> list[dict[str, Any]]:
    rows = []
    for path in sorted(Path(directory).glob("*.json")):
        if path.name in {"summary.json"}:
            continue
        try:
            row = json.loads(path.read_text(encoding="utf-8"))
        except json.JSONDecodeError:
            continue
        if isinstance(row, dict) and "arm" in row and "task_id" in row:
            rows.append(row)
    return rows


def _task_means(rows: list[dict[str, Any]], arm: str) -> dict[tuple[str, str], float]:
    grouped: dict[tuple[str, str], list[float]] = defaultdict(list)
    for row in rows:
        if row.get("arm") == arm and row.get("status") == "success" and isinstance(row.get("score"), (int, float)):
            grouped[(str(row["benchmark"]), str(row["task_id"]))].append(float(row["score"]))
    return {key: sum(values) / len(values) for key, values in grouped.items() if values}


def paired_differences(rows: list[dict[str, Any]], ours: str, rival: str) -> dict[str, list[float]]:
    left, right = _task_means(rows, ours), _task_means(rows, rival)
    by_benchmark: dict[str, list[float]] = defaultdict(list)
    for key in sorted(set(left) & set(right)):
        by_benchmark[key[0]].append(left[key] - right[key])
    return dict(by_benchmark)


def _all(values: dict[str, list[float]]) -> list[float]:
    return [value for group in values.values() for value in group]


def _stratified_mean(groups: list[list[float]]) -> float:
    non_empty = [group for group in groups if group]
    return sum(sum(group) / len(group) for group in non_empty) / max(1, len(non_empty))


def sign_flip(values: dict[str, list[float]], draws: int = 10_000, seed: int = 20261230) -> dict[str, float]:
    # Each benchmark contributes one mean, so Terminal-Bench cannot outweigh
    # DeepSWE merely because it has more tasks.
    observed = _stratified_mean(list(values.values()))
    rng = random.Random(seed)
    extreme = 0
    for _ in range(draws):
        sample_groups = [[value if rng.getrandbits(1) else -value for value in group] for group in values.values()]
        mean = _stratified_mean(sample_groups)
        if abs(mean) >= abs(observed):
            extreme += 1
    return {"estimate": observed, "p_value": (extreme + 1) / (draws + 1), "n_tasks": len(_all(values)), "draws": draws}


def bootstrap(values: dict[str, list[float]], draws: int = 10_000, seed: int = 20261231) -> dict[str, float]:
    rng = random.Random(seed)
    observed_values = _all(values)
    if not observed_values:
        return {"estimate": 0.0, "lower": 0.0, "upper": 0.0, "n_tasks": 0, "draws": draws}
    samples: list[float] = []
    for _ in range(draws):
        chosen_groups = [[rng.choice(group) for _ in group] for group in values.values() if group]
        samples.append(_stratified_mean(chosen_groups))
    samples.sort()
    return {"estimate": sum(observed_values) / len(observed_values), "lower": samples[int(draws * 0.025)], "upper": samples[int(draws * 0.975) - 1], "n_tasks": len(observed_values), "draws": draws}


def holm(p_values: dict[str, float]) -> dict[str, float]:
    ordered = sorted(p_values.items(), key=lambda item: item[1])
    adjusted: dict[str, float] = {}
    previous = 0.0
    for index, (name, value) in enumerate(ordered):
        adjusted_value = min(1.0, max(previous, (len(ordered) - index) * value))
        adjusted[name] = adjusted_value
        previous = adjusted_value
    return adjusted


def claim(interval: dict[str, float], adjusted_p: float, cost_interval: dict[str, float] | None = None) -> str:
    low, high = interval["lower"], interval["upper"]
    if adjusted_p < 0.05 and low > 0:
        return "allowed: solves more tasks than the named rival on the held-out tasks"
    if low <= 0 <= high and abs(low) <= 0.05 and abs(high) <= 0.05 and cost_interval and cost_interval["upper"] < 0:
        return "allowed: same results at lower cost"
    if low <= 0 <= high and abs(low) <= 0.05 and abs(high) <= 0.05:
        return "allowed: no difference detected"
    if low <= 0 <= high:
        return "allowed: no ranking claim, because the interval is wider than ±5 points"
    if high < 0:
        return "allowed: the result is lower, so fix the harness before a new held-out claim"
    return "refused: the section 8.6 evidence gate is not met"


def summarize(rows: list[dict[str, Any]], *, ours: str = "blinkcode", rivals: tuple[str, ...] = ("claude-code", "opencode")) -> dict[str, Any]:
    output: dict[str, Any] = {"comparisons": {}, "infrastructure_failures": defaultdict(lambda: defaultdict(int))}
    for row in rows:
        if row.get("status") == "infrastructure_failure" or row.get("infrastructure_failure"):
            output["infrastructure_failures"][str(row.get("arm"))][str(row.get("benchmark"))] += 1
    output["infrastructure_failures"] = {arm: dict(values) for arm, values in output["infrastructure_failures"].items()}
    p_values: dict[str, float] = {}
    for rival in rivals:
        diffs = paired_differences(rows, ours, rival)
        test = sign_flip(diffs)
        interval = bootstrap(diffs)
        output["comparisons"][rival] = {"paired": test, "interval": interval}
        p_values[rival] = test["p_value"]
    adjusted = holm(p_values)
    for rival, value in adjusted.items():
        output["comparisons"][rival]["holm_p_value"] = value
        output["comparisons"][rival]["claim"] = claim(output["comparisons"][rival]["interval"], value)
    return output


def main() -> int:
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", required=True)
    parser.add_argument("--set", required=True, choices=("development", "held_out"))
    parser.add_argument("--allow-held-out", action="store_true")
    args = parser.parse_args()
    if args.set == "held_out" and not args.allow_held_out:
        parser.error("held-out analysis requires --allow-held-out")
    rows = load_results(args.results)
    summary = summarize(rows)
    summary["set"] = args.set
    summary["rows"] = len(rows)
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
