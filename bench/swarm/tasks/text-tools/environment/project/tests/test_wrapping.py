import pytest

from texttools.wrapping import *


def test_wrapping():
    assert wrap("the quick brown fox", 10) == ["the quick", "brown fox"]
    assert justify("aa bb cc dd", 8)[-1] == "dd"
