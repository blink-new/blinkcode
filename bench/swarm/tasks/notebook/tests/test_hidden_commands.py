# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from notebook.commands import *


def test_hidden():
    import json, pathlib, tempfile
    path = pathlib.Path(tempfile.mkdtemp()) / "notes.json"
    clock = ["2024-05-01T10:00:00"]
    def do(line, read=None):
        return run(line.split(), path, clock[0], read)
    assert do("list") == (1, "no notes") and do("tags") == (1, "no tags") and not path.exists()
    assert do("add Buy milk #home") == (0, "added 1") and do("add -", lambda: "# Plan\nsee [[1]] and [[9]] #work #home\n") == (0, "added 2") and do("add Call Ann, see [[2]] #work") == (0, "added 3")
    assert do("add")[0] == 2 and do("add -", lambda: " \n") == (2, "nothing to add")
    clock[0] = "2024-05-01T12:30:00"
    code, listed = do("list")
    assert code == 0 and [line.split()[0] for line in listed.splitlines()] == ["3", "2", "1"] and all(len(line) == 80 and line.endswith("  2 h ago") for line in listed.splitlines()) and "Plan" in listed and "#home #work" in listed.splitlines()[1]
    assert [line.split()[0] for line in do("list #home milk")[1].splitlines()] == ["1"] and do("list #none") == (1, "no notes")
    assert do("show 2") == (0, "# Plan\nsee [[1]] and [[9]] #work #home\n\n\n-> 1 Buy milk #home\n<- 3 Call Ann, see [[2]] #work") and do("show 1") == (0, "Buy milk #home\n\n<- 2 Plan") and do("show 3")[1].endswith("\n\n-> 2 Plan")
    assert do("tags") == (0, "home 2\nwork 2") and do("edit 3 Call Bob #phone") == (0, "changed 3") and do("tags") == (0, "home 2\nphone 1\nwork 1")
    notes = json.loads(path.read_text(encoding="utf-8"))["notes"]
    assert notes[2]["created"] == "2024-05-01T10:00:00" and notes[2]["changed"] == "2024-05-01T12:30:00" and notes[2]["tags"] == ["phone"]
    assert do("edit 3") [0] == 2 and do("edit 3 -", lambda: "") == (2, "nothing to add") and do("edit 9 x") == (1, "no note 9") and do("show x") == (2, "not a number: x") and do("show") [0] == 2 and do("show -1") == (2, "not a number: -1")
    assert do("rename #Home house") == (0, "renamed in 2 notes") and do("rename phone #tel") == (0, "renamed in 1 note") and do("rename home x") == (1, "no notes with #home") and do("rename house 1x") == (2, "not a tag: 1x") and do("rename house")[0] == 2
    assert do("show 1")[1].startswith("Buy milk #house") and json.loads(path.read_text(encoding="utf-8"))["notes"][0]["changed"] == "2024-05-01T10:00:00"
    assert do("grep MILK") == (0, "1: Buy [milk] #house") and do('grep "Call Bob" #tel -ann') == (0, "3: [Call Bob] #tel") and do("grep zzz") == (1, "no notes") and do("grep")[0] == 2
    before = path.stat().st_mtime_ns
    assert do("rm 1 9") == (1, "no note 9") and do("rm 1 x") == (2, "not a number: x") and do("rm")[0] == 2 and do("list")[0] == 0 and path.stat().st_mtime_ns == before
    assert do("rm 1 3 1") == (0, "removed 1, 3") and do("add new") == (0, "added 4") and do("show 2") == (0, "# Plan\nsee [[1]] and [[9]] #work #house\n")
    for wrong in ["", "fly", "constructor"]:
        code, text = do(wrong)
        assert code == 2 and text.startswith("usage:")
    path.write_text("{")
    code, text = do("add x")
    assert code == 3 and "notes.json" in text and path.read_text() == "{"
