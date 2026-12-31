import pytest

from graphs.paths import *


def test_paths():
    assert shortest({"a": {"b": 1, "c": 5}, "b": {"c": 1}}, "a", "c") == (2, ["a", "b", "c"])
    assert distances({"a": {"b": 3}}, "a") == {"a": 0, "b": 3}
