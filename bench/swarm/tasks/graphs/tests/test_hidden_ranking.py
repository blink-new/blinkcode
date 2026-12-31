# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from graphs.ranking import *


def test_hidden():
    assert rank({}) == {} and rank({"a": []}) == pytest.approx({"a": 1})
    found = rank({"a": ["b", "c"], "b": ["c"], "c": ["a"], "d": ["c"]})
    assert found == pytest.approx({"a": 0.372526, "b": 0.195824, "c": 0.394149, "d": 0.0375}, abs=1e-5)
    sink = rank({"a": ["b"]}, rounds=1)
    assert sink == pytest.approx({"a": 0.075 + 0.2125, "b": 0.075 + 0.2125 + 0.425}) and sum(rank({1: [2, 2, 3], 2: [], 3: [1]}).values()) == pytest.approx(1)
    twice = rank({1: [2, 2, 3]}, rounds=1, damping=1)
    assert twice[2] - 2 / 9 == pytest.approx(2 / 9) and twice[3] - 2 / 9 == pytest.approx(1 / 9)
    assert reach({1: [2], 2: [3], 3: [1]}, 1) == {1, 2, 3} and reach({}, 5) == {5} and reach({1: [2]}, 1, 0) == {1} and len(reach({n: [n + 1] for n in range(20000)}, 0)) == 20001
    assert between([(1, 2), (2, 3)]) == {1: 0, 2: 1, 3: 0} and between([(1, 2), (2, 3), (3, 4), (4, 1)]) == pytest.approx({1: 0.5, 2: 0.5, 3: 0.5, 4: 0.5})
    assert between([("m", n) for n in range(5)])["m"] == 10 and between([(1, 2), (2, 1), (2, 2), (2, 3)])[2] == 1 and between([]) == {}
