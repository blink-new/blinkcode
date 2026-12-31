"""Ablation settings stay explicit, isolated and reproducible."""

from __future__ import annotations

import json
from types import SimpleNamespace

from blinkcode_bench.blinkcode_agent import merge_settings
from blinkcode_bench.compare import parse
from blinkcode_bench.harbor_job import Arm
from blinkcode_bench.source import with_program
from blinkcode_bench.trials import _trajectory_metrics


def test_settings_overlay_keeps_provider_and_model_profile():
    base = {
        "providers": {"bench": {"baseUrl": "http://proxy"}},
        "models": {"deepseek-v4.1-flash-1214": {"contextWindow": 1_000_000}},
    }
    merged = merge_settings(
        base, {"models": {"deepseek-v4.1-flash-1214": {"remindToCheck": False}}, "review": {"when": "never"}}
    )
    assert merged["providers"]["bench"]["baseUrl"] == "http://proxy"
    assert merged["models"]["deepseek-v4.1-flash-1214"] == {
        "contextWindow": 1_000_000,
        "remindToCheck": False,
    }
    assert merged["review"] == {"when": "never"}


def test_compare_parse_registers_each_switch():
    common = [
        "--set",
        "development",
        "--model",
        "deepseek-v4.1-flash-1214",
        "--effort",
        "high",
        "--repeats",
        "1",
        "--out",
        "/tmp/ablation",
    ]
    assert parse([*common, "--ablation", "review-off"]).blinkcode_settings == {"review": {"when": "never"}}
    assert parse([*common, "--ablation", "reminder-off"]).blinkcode_settings == {
        "models": {"deepseek-v4.1-flash-1214": {"remindToCheck": False}}
    }
    own = parse([*common, "--ablation", "own-addresses"])
    assert own.blinkcode_settings is None and own.blinkcode_measure == "own-addresses"
    look = parse([*common, "--ablation", "own-look"])
    assert look.blinkcode_settings == {"review": {"when": "always"}}
    assert look.blinkcode_measure == "own-look"
    both = parse([*common, "--measure", "own-look,own-addresses", "--review-when", "always"])
    assert both.blinkcode_settings == {"review": {"when": "always"}}
    assert both.blinkcode_measure == "own-look,own-addresses"
    all_three = parse([*common, "--measure", "many-edits,edit-list,larger-reads"])
    assert all_three.blinkcode_measure == "many-edits,edit-list,larger-reads"


def test_source_records_ablation_in_blinkcode_arm(tmp_path):
    binary = tmp_path / "blinkcode"
    binary.write_bytes(b"scripted")
    arm = Arm("blinkcode", "Blink Code", "blinkcode_bench.blinkcode_agent:BlinkCode", "1", "-", "chat")
    [ready] = with_program(
        [arm], binary, settings={"review": {"when": "never"}}, measure="own-addresses", max_budget_usd=5
    )
    assert json.dumps(ready.kwargs["settings"], sort_keys=True) == '{"review": {"when": "never"}}'
    assert ready.kwargs["measure"] == "own-addresses"
    assert ready.kwargs["max_budget_usd"] == 5


def test_ablation_report_pairs_solve_time_cost_review_and_cache(tmp_path):
    from blinkcode_bench.ablations import compare

    run_json = {
        "set": "development",
        "model": "m",
        "effort": "high",
        "tasks": [{"name": "t"}],
        "repeats": 1,
        "ablation": "baseline",
    }
    variant_json = {**run_json, "ablation": "review-off"}
    base = tmp_path / "base"
    variant = tmp_path / "variant"
    base.mkdir()
    variant.mkdir()
    (base / "run.json").write_text(json.dumps(run_json))
    (variant / "run.json").write_text(json.dumps(variant_json))
    common = {
        "event": "ended",
        "arm": "blinkcode",
        "key": "blinkcode|b|t|0",
        "attempt": 1,
        "model": "m",
        "benchmark": "b",
        "task": "t",
        "repeat": 0,
        "score": 1,
        "outcome": "solved",
        "cost_usd": 2,
        "agent_seconds": 3,
        "receipt_reviewed": True,
        "receipt_not_reviewed": None,
        "cache_read_input_tokens": 9,
        "calls": 4,
        "edits_per_answer": 0.5,
        "read_calls": 2,
        "sed_n_calls": 1,
    }
    (base / "trials.jsonl").write_text(json.dumps(common) + "\n")
    (variant / "trials.jsonl").write_text(
        json.dumps(
            {
                **common,
                "score": 0,
                "cost_usd": 1,
                "agent_seconds": 4,
                "receipt_reviewed": False,
                "receipt_not_reviewed": "disabled",
                "cache_read_input_tokens": 2,
                "calls": 3,
                "edits_per_answer": 0.25,
                "read_calls": 1,
                "sed_n_calls": 2,
            }
        )
        + "\n"
    )
    result = compare(base, variant)
    assert result["solve_delta_variant_minus_baseline"] == -1
    assert result["seconds_delta_variant_minus_baseline"] == 1
    assert result["dollars_delta_variant_minus_baseline"] == -1
    assert (result["baseline_reviewed"], result["variant_not_reviewed"]) == (1, 1)
    assert (result["baseline_cache_read_input_tokens"], result["variant_cache_read_input_tokens"]) == (9, 2)
    assert result["calls_delta_variant_minus_baseline"] == -1
    assert result["edits_per_answer_delta_variant_minus_baseline"] == -0.25


def test_trajectory_metrics_count_edits_and_read_choices(tmp_path):
    trajectory = tmp_path / "trajectory.json"
    trajectory.write_text(
        json.dumps(
            {
                "steps": [
                    {
                        "source": "agent",
                        "tool_calls": [
                            {"function_name": "Read", "arguments": {"file_path": "a.py"}},
                            {"function_name": "Edit", "arguments": {"edits": [{}, {}]}},
                        ],
                    },
                    {
                        "source": "agent",
                        "tool_calls": [
                            {"function_name": "Bash", "arguments": {"command": "sed -n '1,20p' a.py"}}
                        ],
                    },
                ],
                "subagent_trajectories": [],
            }
        )
    )
    got = _trajectory_metrics(SimpleNamespace(trajectory=trajectory))
    assert got == {"answers": 2, "edits": 2, "edits_per_answer": 1, "read_calls": 1, "sed_n_calls": 1}
