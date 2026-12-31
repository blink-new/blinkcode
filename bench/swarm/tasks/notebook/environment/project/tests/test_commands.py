import pytest

from notebook.commands import *


def test_commands():
    import pathlib, tempfile
    path = pathlib.Path(tempfile.mkdtemp()) / "notes.json"
    assert run(["add", "Buy", "#milk"], path, "2024-05-01T10:00:00") == (0, "added 1")
    assert run(["show", "1"], path, "2024-05-01T10:00:00") == (0, "Buy #milk")
