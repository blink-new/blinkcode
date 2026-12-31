import pytest

from measures.amounts import *


def test_amounts():
    from fractions import Fraction
    assert parse("1 1/2 cups milk") == (Fraction(3, 2), Fraction(3, 2), "cups milk")
    assert show(Fraction(5, 2)) == "2½"
