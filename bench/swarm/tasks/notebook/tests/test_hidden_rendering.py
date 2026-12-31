# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from notebook.rendering import *


def test_hidden():
    now = "2024-05-08T09:00:00"
    for then, wanted in {"2024-05-08T08:59:01": "just now", "2024-05-08T08:59:00": "1 min ago", "2024-05-08T10:00:00": "just now", "2024-05-08T08:00:01": "59 min ago", "2024-05-08T08:00:00": "1 h ago", "2024-05-08T00:00:00": "9 h ago", "2024-05-07T22:00:00": "11 h ago", "2024-05-07T21:00:00": "yesterday", "2024-05-07T00:00:00": "yesterday", "2024-05-06T23:59:59": "2 days ago", "2024-05-02T00:00:00": "6 days ago", "2024-05-01T23:00:00": "2024-05-01"}.items():
        assert ago(then, now) == wanted, then
    rows = [(7, "Short", ["a", "b"], "now"), (12, "A title that is far too long", [], "yesterday"), (3, "x", ["t"], "")]
    lines = table(rows, 40)
    assert lines == [" 7  Short" + " " * 19 + "  #a #b  now", "12  A title that is far too …  yesterday", " 3  x" + " " * 31 + "  #t"]
    assert len(lines[0]) == 40 and len(lines[1]) == 40 and lines[1].startswith("12  A title that is far") and lines[1].endswith("…  yesterday") and len(lines[2]) == 40
    assert table([]) == [] and table([(1, "abcdefghijklmnop", ["long-tag"] * 3, "now")], 20)[0].startswith("1  abcdefghi…  #long-tag")
    assert highlight("Ababa cab", ["aba", "C"]) == "[Ababa] [c]ab" and highlight("abcd", ["ab", "cd"]) == "[abcd]" and highlight("x", []) == "x" and highlight("x", ["", "y"]) == "x" and highlight("a.b", ["."], "<", ">") == "a<.>b" and highlight("aa", ["a"], "*", "*") == "*aa*"
