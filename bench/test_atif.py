"""Stream parser edge cases from the builder edge-case registry."""
from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from bench.atif import stream_json_to_atif


class AtifStreamEdgeTests(unittest.TestCase):
    def test_MODEL_005_many_events_and_large_event(self) -> None:
        lines = ['{"type":"message","content":"' + ('x' * 200_000) + '"}'] + ['{"type":"result","usage":{"completion_tokens":1}}'] * 500
        with tempfile.TemporaryDirectory() as directory:
            result = stream_json_to_atif(lines, task_id="t", harness="h", model="m", version="v", output_path=Path(directory) / "trajectory.json")
        self.assertEqual(len(result["events"]), 501)
        self.assertEqual(result["metadata"]["malformed_stream_lines"], 0)

    def test_MODEL_006_blank_lines_and_data_prefix(self) -> None:
        lines = ["", 'data:{"type":"message"}', "", 'data:  {"type":"result"}']
        with tempfile.TemporaryDirectory() as directory:
            result = stream_json_to_atif(lines, task_id="t", harness="h", model="m", version="v", output_path=Path(directory) / "trajectory.json")
        self.assertEqual([event["kind"] for event in result["events"]], ["message", "result"])

    def test_MODEL_007_crlf_and_lone_cr_are_accepted(self) -> None:
        for ending in ("\n", "\r\n", "\r"):
            with tempfile.TemporaryDirectory() as directory:
                result = stream_json_to_atif([f'{{"type":"result"}}{ending}'], task_id="t", harness="h", model="m", version="v", output_path=Path(directory) / "trajectory.json")
            self.assertEqual(result["events"][0]["kind"], "result")

    def test_MODEL_008_optional_data_space_is_accepted(self) -> None:
        lines = ['data:{"type":"result"}', 'data:  {"type":"result"}']
        with tempfile.TemporaryDirectory() as directory:
            result = stream_json_to_atif(lines, task_id="t", harness="h", model="m", version="v", output_path=Path(directory) / "trajectory.json")
        self.assertEqual(len(result["events"]), 2)
