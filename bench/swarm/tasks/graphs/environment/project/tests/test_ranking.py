import pytest

from graphs.ranking import *


def test_ranking():
    assert rank({"a": ["b"], "b": ["a"]}) == pytest.approx({"a": 0.5, "b": 0.5})
    assert reach({1: [2], 2: [3]}, 1, 1) == {1, 2}
