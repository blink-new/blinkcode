# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from graphs.order import *


def test_hidden():
    assert order({}) == [] and stages({}) == [] and order({"x": []}) == ["x"]
    assert order({"d": ["b"], "a": ["c"], "b": [], "c": []}) == ["b", "c", "a", "d"] and order({"a": ["c", "c"], "b": ["c"]}) == ["c", "a", "b"]
    assert stages({"d": ["b", "c"], "c": ["b"], "b": ["a"], "e": ["a"], "f": []}) == [["a", "f"], ["b", "e"], ["c"], ["d"]]
    for call in (order, stages):
        with pytest.raises(CircleError) as caught:
            call({"z": ["m"], "m": ["b"], "b": ["m"], "free": []})
        assert caught.value.circle == ["b", "m"]
    with pytest.raises(CircleError) as caught:
        order({"c": ["a"], "a": ["b"], "b": ["c"], "x": ["c"]})
    assert caught.value.circle == ["a", "b", "c"] and isinstance(caught.value, ValueError)
    with pytest.raises(CircleError) as caught:
        order({"me": ["me"]})
    assert caught.value.circle == ["me"]
    chain = {n: [n - 1] for n in range(1, 20000)}
    assert order(chain) == list(range(20000)) and len(stages(chain)) == 20000
