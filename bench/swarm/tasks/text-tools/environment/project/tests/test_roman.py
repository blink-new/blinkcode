import pytest

from texttools.roman import *


def test_roman():
    assert to_roman(14) == "XIV"
    assert from_roman("XIV") == 14
