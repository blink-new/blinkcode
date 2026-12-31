# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from logtools.joining import *


def test_hidden():
    from itertools import count, islice
    assert list(merge_logs([(1, "z"), (1, "a")], [(0, "q"), (1, "b")])) == [(0, "q"), (1, "z"), (1, "a"), (1, "b")] and list(merge_logs()) == []
    assert list(islice(merge_logs(((n, "x") for n in count(0, 2)), ((n, "y") for n in count(1, 2))), 4)) == [(0, "x"), (1, "y"), (2, "x"), (3, "y")]
    lines = ["  first\n", "ERROR no\r\n", "Traceback (most recent)\n", "\n", "\tat x\n", "Caused by: y", "INFO ok"]
    assert list(join_lines(iter(lines))) == ["  first", "ERROR no\nTraceback (most recent)\n\tat x\nCaused by: y", "INFO ok"] and list(join_lines([])) == [] and list(join_lines(["Caused by: x"])) == ["Caused by: x"]
    early = join_lines(iter_ for iter_ in ["a", "b", 5])
    assert next(early) == "a"
    assert list(shorten(["a"] * 5 + ["b"] + ["a"] * 4 + ["c"] * 3)) == ["a", "a", "a", "(repeated 2 more times)", "b", "a", "a", "a", "(repeated 1 more time)", "c", "c", "c"]
    assert list(shorten(["x", "x"], most=1)) == ["x", "(repeated 1 more time)"] and list(shorten([])) == [] and list(shorten([None, None, None], 1)) == [None, "(repeated 2 more times)"]
    read = []
    def source():
        for line in ["a", "a", "b"]:
            read.append(line)
            yield line
    assert next(shorten(source())) == "a" and read == ["a"]
