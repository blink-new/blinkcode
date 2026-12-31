import pytest

from readers.ini import *


def test_ini():
    assert parse("[a]\nx = 1\n") == {"a": {"x": "1"}}
