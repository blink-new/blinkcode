# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from dates.feasts import *


def test_hidden():
    from datetime import date
    assert [easter(y) for y in (1961, 2000, 2008, 2019, 2025, 2038, 1818)] == [date(1961, 4, 2), date(2000, 4, 23), date(2008, 3, 23), date(2019, 4, 21), date(2025, 4, 20), date(2038, 4, 25), date(1818, 3, 22)]
    with pytest.raises(ValueError):
        easter(1582)
    assert nth_weekday(2024, 5, 0, -1) == date(2024, 5, 27) and nth_weekday(2024, 12, 1, -1) == date(2024, 12, 31) and nth_weekday(2024, 2, 3, 5) == date(2024, 2, 29) and nth_weekday(2024, 3, 4, -5) == date(2024, 3, 1)
    for bad in [(2024, 2, 4, 5), (2024, 2, 4, 0), (2024, 2, 4, -5), (2024, 2, 7, 1)]:
        with pytest.raises(ValueError):
            nth_weekday(*bad)
    y21 = us_holidays(2021)
    assert y21[date(2021, 7, 5)] == "Independence Day (observed)" and y21[date(2021, 12, 24)] == "Christmas Day (observed)" and y21[date(2021, 12, 31)] == "New Year's Day (observed)" and y21[date(2021, 6, 18)] == "Juneteenth (observed)"
    assert len(y21) == 15
    y20 = us_holidays(2020)
    assert "Juneteenth" not in y20.values() and y20[date(2020, 1, 20)] == "Martin Luther King Jr. Day" and y20[date(2020, 5, 25)] == "Memorial Day" and y20[date(2020, 7, 3)] == "Independence Day (observed)" and len(y20) == 11
    y22 = us_holidays(2022)
    assert date(2021, 12, 31) not in y22 and all(day.year == 2022 for day in y22) and y22[date(2022, 1, 1)] == "New Year's Day"
    assert us_holidays(2023)[date(2023, 1, 2)] == "New Year's Day (observed)"
