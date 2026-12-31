import pytest

from dates.sheets import *


def test_sheets():
    from datetime import date
    assert month_sheet(2024, 5).splitlines()[:3] == ["      May 2024", "Mo Tu We Th Fr Sa Su", "       1  2  3  4  5"]
    assert quarter(date(2024, 5, 1)) == (2024, 2)
