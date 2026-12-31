# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from measures.scaling import *


def test_hidden():
    from fractions import Fraction as F
    soup = Recipe("Soup", 4, [(1, "l", "water"), (3, None, "carrots"), (None, None, "salt"), (1, "pinch", "pepper"), (2, "g", "to taste: chili"), (F(1, 2), None, "onion")])
    copy = list(soup.lines)
    three = soup.scale(3)
    assert three.lines == [(F(3, 4), "l", "water"), (F(5, 2), None, "carrots"), (None, None, "salt"), (1, "pinch", "pepper"), (2, "g", "to taste: chili"), (F(1, 2), None, "onion")] and three.serves == 3 and three.title == "Soup" and soup.lines == copy
    assert soup.scale(4).lines == copy and soup.scale(1).lines[1][0] == 1
    stew = Recipe("Stew", 4, [(2, None, "Carrots"), (500, "ml", "water"), (None, None, "Salt"), (5, "g", "salt"), (1, "l", "Water"), (1, "l", "water")])
    both = soup.add(stew)
    assert both.title == "Soup and Stew" and both.lines == [(3, "l", "water"), (5, None, "carrots"), (None, None, "salt"), (1, "pinch", "pepper"), (2, "g", "to taste: chili"), (F(1, 2), None, "onion"), (500, "ml", "water"), (5, "g", "salt")]
    assert both.total("WATER") == {"l": 3, "ml": 500} and both.total("none") == {} and both.total("salt") == {"g": 5} and soup.lines == copy
    assert shopping([soup.scale(3), stew]) == [(5, None, "carrots"), (1, None, "onion"), (1, "pinch", "pepper"), (5, "g", "salt"), (2, "g", "to taste: chili"), (F(11, 4), "l", "water"), (500, "ml", "water")]
    assert shopping([]) == [] and shopping([soup])[3] == (None, None, "salt") and shopping([Recipe("a", 1, [(1, "g", "x"), (1, None, "x")])]) == [(1, None, "x"), (1, "g", "x")]
    for call in [lambda: Recipe("a", 0, []), lambda: soup.scale(0), lambda: soup.add(three)]:
        with pytest.raises(ValueError):
            call()
