import pytest

from measures.scaling import *


def test_scaling():
    soup = Recipe("Soup", 2, [(1, "l", "water"), (3, None, "carrots"), (None, None, "salt")])
    assert soup.scale(4).lines == [(2, "l", "water"), (6, None, "carrots"), (None, None, "salt")]
