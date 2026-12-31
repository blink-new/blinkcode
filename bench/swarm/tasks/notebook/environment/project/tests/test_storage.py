import pytest

from notebook.storage import *


def test_storage():
    import tempfile, pathlib
    path = pathlib.Path(tempfile.mkdtemp()) / "notes.json"
    data = load(path)
    assert add(data, "hi", ["b", "a"], "t")["tags"] == ["a", "b"]
    save(path, data)
    assert load(path) == data
