# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from matrix.solving import *


def test_hidden():
    from fractions import Fraction as F
    assert solve([[0, 1], [1, 0]], [3, 5]) == [5, 3] and solve([[2, 1], [1, 3]], [3, 5]) == [F(4, 5), F(7, 5)] and solve([[F(1, 2)]], [1]) == [2] and all(isinstance(x, F) for x in solve([[1]], [1]))
    assert determinant([[0, 1], [1, 0]]) == -1 and determinant([[1, 2], [2, 4]]) == 0 and type(determinant([[3]])) is int and determinant([[10**20, 1], [1, 1]]) == 10**20 - 1 and determinant([[2, 0, 1], [1, 3, 2], [1, 1, 1]]) == 0
    assert determinant([[0, 0, 1], [0, 1, 0], [1, 0, 0]]) == -1 and determinant([[F(1, 2)]]) == F(1, 2)
    a = [[2, 5, 1], [1, 3, 2], [1, 1, 1]]
    assert determinant(a) == 5
    back = inverse(a)
    assert [[sum(a[y][k] * back[k][x] for k in range(3)) for x in range(3)] for y in range(3)] == [[1, 0, 0], [0, 1, 0], [0, 0, 1]] and a == [[2, 5, 1], [1, 3, 2], [1, 1, 1]]
    assert rank([[1, 2, 3], [2, 4, 6]]) == 1 and rank([[0, 0]]) == 0 and rank([[1, 0], [0, 1], [1, 1]]) == 2 and rank([[0, 1, 2], [0, 2, 5]]) == 2
    for call in [lambda: solve([[1, 2], [2, 4]], [1, 2]), lambda: solve([[1]], [1, 2]), lambda: solve([[1, 2]], [1]), lambda: inverse([[1, 1], [1, 1]]), lambda: determinant([[1, 2]]), lambda: rank([[1], [1, 2]]), lambda: rank([])]:
        with pytest.raises(ValueError):
            call()
