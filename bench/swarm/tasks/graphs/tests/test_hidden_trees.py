# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from graphs.trees import *


def test_hidden():
    assert cheapest_tree([]) == (0, []) and cheapest_tree([(1, 1, 5)]) == (0, []) and cheapest_tree([(1, 2, -5), (2, 1, 3), (3, 4, 1)]) == (-4, [(1, 2, -5), (3, 4, 1)])
    same = [("d", "a", 2), ("a", "b", 2), ("b", "d", 2), ("d", "c", 1)]
    assert cheapest_tree(same) == (5, [("d", "c", 1), ("d", "a", 2), ("a", "b", 2)])
    tree = {"r": ["a", "b"], "a": ["c", "d"], "d": ["e"], "other": ["x"]}
    assert parents(tree, "r") == {"r": None, "a": "r", "b": "r", "c": "a", "d": "a", "e": "d"} and parents(tree, "a") == {"a": None, "c": "a", "d": "a", "e": "d"}
    assert depths(tree, "r") == {"r": 0, "a": 1, "b": 1, "c": 2, "d": 2, "e": 3}
    assert common(tree, "r", "c", "e") == "a" and common(tree, "r", "a", "e") == "a" and common(tree, "r", "e", "b") == "r" and common(tree, "r", "e", "e") == "e"
    for bad in [{1: [2, 3], 2: [3]}, {1: [2], 2: [1]}, {1: [1]}]:
        with pytest.raises(ValueError):
            parents(bad, 1)
    with pytest.raises(KeyError):
        common(tree, "r", "x", "a")
    chain = {n: [n + 1] for n in range(20000)}
    assert depths(chain, 0)[20000] == 20000 and common(chain, 0, 19999, 5) == 5
    source = [(n, n * 7919 % 5000, n * 31 % 97) for n in range(5000)]
    assert cheapest_tree(source)[0] == sum(edge[2] for edge in cheapest_tree(source)[1])
