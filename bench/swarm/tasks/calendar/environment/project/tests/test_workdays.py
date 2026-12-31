import pytest

from dates.workdays import *


def test_workdays():
    from datetime import date
    assert add_workdays(date(2024, 5, 3), 1) == date(2024, 5, 6)
    assert workdays_between(date(2024, 5, 6), date(2024, 5, 13)) == 5
