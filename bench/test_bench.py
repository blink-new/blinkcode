"""End-to-end tests for the no-login benchmark control plane."""
from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from bench.sets import HeldOutAccessError, load_split, make_split
from bench.stats import bootstrap, holm, sign_flip


class BenchmarkControlPlaneTests(unittest.TestCase):
    def test_fixed_seed_keeps_task_membership(self) -> None:
        catalog = {"development": {"a": ["1", "2"]}, "held_out": {"b": ["3"]}}
        first = make_split(catalog, 20261230)
        second = make_split(catalog, 20261230)
        self.assertEqual(first["development"], second["development"])
        self.assertEqual(first["held_out"], second["held_out"])

    def test_held_out_requires_explicit_flag(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "split.json"
            path.write_text(json.dumps(make_split({"development": {}, "held_out": {"b": ["3"]}}, 1)))
            with self.assertRaises(HeldOutAccessError):
                load_split(path, "held_out", audit_path=Path(directory) / "audit.jsonl")
            load_split(path, "held_out", allow_held_out=True, audit_path=Path(directory) / "audit.jsonl")
            self.assertIn('"explicit_held_out_flag": true', (Path(directory) / "audit.jsonl").read_text())

    def test_sign_flip_and_bootstrap_are_task_level(self) -> None:
        values = {"one": [0.10, 0.20], "two": [0.05]}
        self.assertEqual(sign_flip(values, draws=100)["n_tasks"], 3)
        self.assertEqual(bootstrap(values, draws=100)["n_tasks"], 3)
        self.assertEqual(holm({"a": 0.01, "b": 0.04})["a"], 0.02)


if __name__ == "__main__":
    unittest.main()
