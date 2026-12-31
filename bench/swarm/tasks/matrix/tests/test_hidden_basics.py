# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from matrix.basics import *


def test_hidden():
    a = [[1, 2, 3], [4, 5, 6]]
    assert multiply(a, transpose(a)) == [[14, 32], [32, 77]] and transpose(a) == [[1, 4], [2, 5], [3, 6]] and add(a, a) == [[2, 4, 6], [8, 10, 12]] and identity(2) == [[1, 0], [0, 1]]
    assert power([[1, 1], [1, 0]], 10) == [[89, 55], [55, 34]] and power([[2]], 200) == [[2**200]] and power([[5, 6], [7, 8]], 0) == [[1, 0], [0, 1]] and power([[1, 1], [0, 1]], 10**6) == [[1, 10**6], [0, 1]]
    assert turn(a) == [[4, 1], [5, 2], [6, 3]] and turn(a, -1) == [[3, 6], [2, 5], [1, 4]] and turn(a, 2) == [[6, 5, 4], [3, 2, 1]] and turn(a, 8) == a and turn(a, 0) is not a
    assert spiral([[1, 2, 3], [4, 5, 6], [7, 8, 9]]) == [1, 2, 3, 6, 9, 8, 7, 4, 5] and spiral(a) == [1, 2, 3, 6, 5, 4] and spiral([[1], [2], [3]]) == [1, 2, 3] and spiral([[1, 2, 3, 4]]) == [1, 2, 3, 4]
    assert a == [[1, 2, 3], [4, 5, 6]]
    for call in [lambda: multiply(a, a), lambda: add(a, [[1]]), lambda: power(a, 2), lambda: power([[1]], -1), lambda: transpose([[1, 2], [3]]), lambda: spiral([]), lambda: turn([[]]), lambda: identity(0)]:
        with pytest.raises(ValueError):
            call()
