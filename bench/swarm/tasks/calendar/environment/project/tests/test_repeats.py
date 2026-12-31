import pytest

from dates.repeats import *


def test_repeats():
    from datetime import date
    assert occurrences("FREQ=DAILY", date(2024, 1, 1), 2) == [date(2024, 1, 1), date(2024, 1, 2)]
