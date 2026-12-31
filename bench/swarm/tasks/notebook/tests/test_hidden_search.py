# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from notebook.search import *


def test_hidden():
    def note(number, text, tags="", changed="2024-05-01"):
        return {"id": number, "text": text, "tags": tags.split(), "changed": f"{changed}T10:00:00"}
    notes = [note(1, "Milk, milk and tea", "home"), note(2, "Tea with Ann", "work-a", "2024-05-03"), note(3, "milk", "work-b home", "2024-05-02"), note(4, "nothing", "", "2024-05-02"), note(5, "a big idea", "work")]
    def ids(query):
        return "".join(str(found["id"]) for found in search(notes, query))
    for query, wanted in {"": "24351", "milk": "13", "MILK -tea": "3", "#home": "31", "#work-*": "23", "#work": "5", "-#home": "245", "tea milk": "1", '"with ann"': "2", '-"big idea" -#home': "24", "since:2024-05-02": "243", "until:2024-05-02 since:2024-05-02": "43", "-since:2024-05-02": "51", "#home milk until:2024-05-01": "1", "xyz": "", "tea": "21", "since:soon": ""}.items():
        assert ids(query) == wanted, query
    kept = list(notes)
    search(notes, "tea")
    assert notes == kept
    text = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen"
    assert snippet(text, "seven", 15) == "… six seven eigh…"
    assert snippet(text, "seven", 15).strip("…") in text and "seven" in snippet(text, "seven", 15)
    assert snippet(text, "one", 10) == "one two th…" and snippet(text, "fourteen", 10) == "…n fourteen" and snippet(text, "#seven -two", 7) == "one two…" and snippet("a\n  b", "", 60) == "a b" and snippet("short", "none") == "short" and snippet(text, "zzz nine", 4) == "…nine…" and snippet("", "x") == ""
