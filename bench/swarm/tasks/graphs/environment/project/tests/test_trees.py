import pytest

from graphs.trees import *


def test_trees():
    assert cheapest_tree([("a", "b", 1), ("b", "c", 2), ("a", "c", 3)]) == (3, [("a", "b", 1), ("b", "c", 2)])
    assert common({1: [2, 3], 3: [4, 5]}, 1, 4, 5) == 3
