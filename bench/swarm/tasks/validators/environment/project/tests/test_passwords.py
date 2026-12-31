import pytest

from validators.passwords import *


def test_passwords():
    assert problems("Tr0ub4dor&3x") == []
    assert problems("abc") == ["short", "case", "digit"]
