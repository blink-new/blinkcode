import pytest

from dates.feasts import *


def test_feasts():
    from datetime import date
    assert easter(2024) == date(2024, 3, 31)
    assert nth_weekday(2024, 11, 3, 4) == date(2024, 11, 28)
