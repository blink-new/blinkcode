"""Command line entry point for the repeatable benchmark."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from .runner import expected_budget, load_config, run
from .sets import make_split
from .speed import run as run_speed


def main() -> int:
    parser = argparse.ArgumentParser(prog="python3 -m bench.cli")
    sub = parser.add_subparsers(dest="command", required=True)

    split = sub.add_parser("split", help="write a deterministic task split")
    split.add_argument("--catalog", required=True)
    split.add_argument("--seed", required=True, type=int)
    split.add_argument("--out", required=True)

    budget = sub.add_parser("budget", help="print a dry-run cost and time estimate")
    budget.add_argument("--config", required=True)
    budget.add_argument("--task-count", type=int, default=None)

    execute = sub.add_parser("run", help="run development or explicitly unlocked held-out tasks")
    execute.add_argument("--config", required=True)
    execute.add_argument("--split")
    execute.add_argument("--set", dest="requested_set", choices=("development", "held_out"), default="development")
    execute.add_argument("--results")
    execute.add_argument("--allow-held-out", action="store_true")
    execute.add_argument("--scripted", action="store_true")
    execute.add_argument("--scores")

    analysis = sub.add_parser("analyze", help="paired sign-flip analysis")
    analysis.add_argument("--results", required=True)
    analysis.add_argument("--set", required=True, choices=("development", "held_out"))
    analysis.add_argument("--allow-held-out", action="store_true")

    speed = sub.add_parser("speed", help="fresh-process overhead measurements")
    speed.add_argument("--config", required=True)
    speed.add_argument("--scripted", action="store_true")
    speed.add_argument("--out")

    args = parser.parse_args()
    if args.command == "split":
        catalog = json.loads(Path(args.catalog).read_text(encoding="utf-8"))
        payload = make_split(catalog, args.seed)
        destination = Path(args.out)
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        print(json.dumps({"out": str(destination), "seed": args.seed, "catalog_sha256": payload["catalog_sha256"]}, indent=2))
        return 0
    if args.command == "budget":
        config = load_config(args.config)
        task_count = args.task_count
        if task_count is None:
            split = json.loads(Path(config.raw["split"]).read_text(encoding="utf-8"))
            task_count = len(split.get("development", []))
        estimate = expected_budget(config, task_count, len(config.raw.get("arms", [])))
        print(json.dumps({"dry_run": True, **estimate, "budget_limit_usd": config.budget, "hours_limit": config.hours_limit}, indent=2))
        return 0
    if args.command == "run":
        config = load_config(args.config)
        return run(config, split_path=args.split or config.raw["split"], requested_set=args.requested_set,
                   results_dir=args.results or config.raw["results_dir"], allow_held_out=args.allow_held_out,
                   scripted=args.scripted, scores_path=args.scores)
    if args.command == "analyze":
        if args.set == "held_out" and not args.allow_held_out:
            parser.error("held-out analysis requires --allow-held-out")
        from .stats import summarize, load_results
        summary = summarize(load_results(args.results))
        summary.update({"set": args.set, "rows": len(load_results(args.results))})
        print(json.dumps(summary, indent=2, sort_keys=True))
        return 0
    if args.command == "speed":
        config = json.loads(Path(args.config).read_text(encoding="utf-8"))
        result = run_speed(config, scripted=args.scripted)
        payload = json.dumps(result, indent=2, sort_keys=True)
        if args.out:
            Path(args.out).write_text(payload + "\n", encoding="utf-8")
        print(payload)
        return 0
    return 2

if __name__ == "__main__":
    raise SystemExit(main())
