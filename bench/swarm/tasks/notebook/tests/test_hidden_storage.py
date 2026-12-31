# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from notebook.storage import *


def test_hidden():
    import json, pathlib, tempfile
    folder = pathlib.Path(tempfile.mkdtemp())
    path = folder / "deep" / "er" / "notes.json"
    data = load(path)
    assert data == {"next": 1, "notes": []} and not path.parent.exists()
    first, second = add(data, "é", ["x", "x"], "2024-05-01T10:00:00"), add(data, "b", [], "t")
    assert first == {"id": 1, "text": "é", "tags": ["x"], "created": "2024-05-01T10:00:00", "changed": "2024-05-01T10:00:00"} and second["id"] == 2
    save(str(path), data)
    assert path.read_text(encoding="utf-8").startswith('{\n "next": 3') and "é" in path.read_text(encoding="utf-8") and [file.name for file in path.parent.iterdir()] == ["notes.json"]
    assert remove(data, 2) == second and remove(data, 2) is None and find(data, 2) is None and find(data, 1) is data["notes"][0] and add(data, "c", [], "t")["id"] == 3
    save(path, data)
    assert sorted(file.name for file in path.parent.iterdir()) == ["notes.json", "notes.json.bak"] and len(json.loads((path.parent / "notes.json.bak").read_text(encoding="utf-8"))["notes"]) == 2 and load(path) == data
    with pytest.raises(TypeError):
        save(path, {"next": 1, "notes": [object()]})
    assert load(path) == data and sorted(file.name for file in path.parent.iterdir()) == ["notes.json", "notes.json.bak"]
    for bad in ["{", "[]", '{"next": "1", "notes": []}', '{"next": 1}', '{"next": 1, "notes": {}}', ""]:
        path.write_text(bad)
        with pytest.raises(DamagedFile, match="notes.json"):
            load(path)
    assert issubclass(DamagedFile, ValueError)
