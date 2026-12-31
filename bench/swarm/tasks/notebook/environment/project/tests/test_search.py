import pytest

from notebook.search import *


def test_search():
    notes = [{"id": 1, "text": "Buy milk", "tags": ["home"], "changed": "2024-05-01T10:00:00"}, {"id": 2, "text": "Call Ann", "tags": [], "changed": "2024-05-02T10:00:00"}]
    assert [note["id"] for note in search(notes, "milk")] == [1] and [note["id"] for note in search(notes, "")] == [2, 1]
