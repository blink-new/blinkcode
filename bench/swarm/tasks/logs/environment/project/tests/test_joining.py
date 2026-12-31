import pytest

from logtools.joining import *


def test_joining():
    assert list(merge_logs([(1, "a"), (3, "c")], [(2, "b")])) == [(1, "a"), (2, "b"), (3, "c")]
    assert list(join_lines(["a", " b", "c"])) == ["a\n b", "c"]
