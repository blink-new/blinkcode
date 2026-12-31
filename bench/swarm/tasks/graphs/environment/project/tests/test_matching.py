import pytest

from graphs.matching import *


def test_matching():
    assert pair({"ann": ["x", "y"], "bob": ["x"]}) == {"ann": "y", "bob": "x"}
    assert flow([("s", "a", 3), ("a", "t", 2)], "s", "t") == 2
