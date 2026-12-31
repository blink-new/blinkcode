import pytest

from graphs.order import *


def test_order():
    assert order({"b": ["a"], "c": ["b"]}) == ["a", "b", "c"]
    assert stages({"c": ["a", "b"]}) == [["a", "b"], ["c"]]
