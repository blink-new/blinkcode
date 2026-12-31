import pytest

from dates.spans import *


def test_spans():
    from datetime import date
    assert age(date(2000, 5, 5), date(2024, 5, 4)) == 23
    assert add_months(date(2024, 1, 31), 1) == date(2024, 2, 29)
