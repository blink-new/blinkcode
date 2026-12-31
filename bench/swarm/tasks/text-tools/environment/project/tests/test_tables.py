import pytest

from texttools.tables import *


def test_tables():
    assert render([["a", 1], ["bb", 22]]) == "a   1\nbb  22"
