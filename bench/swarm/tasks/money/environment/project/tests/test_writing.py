import pytest

from money.writing import *


def test_writing():
    assert format_money(123450) == "$1,234.50"
    assert parse_money("$1,234.50") == 123450
