# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from dates.spans import *


def test_hidden():
    from datetime import date
    assert age(date(2000, 5, 5), date(2024, 5, 5)) == 24 and age(date(2000, 2, 29), date(2023, 2, 28)) == 22 and age(date(2000, 2, 29), date(2023, 3, 1)) == 23 and age(date(2000, 2, 29), date(2024, 2, 29)) == 24 and age(date(2024, 1, 1), date(2024, 1, 1)) == 0
    with pytest.raises(ValueError):
        age(date(2024, 1, 2), date(2024, 1, 1))
    assert add_months(date(2024, 3, 31), -1) == date(2024, 2, 29) and add_months(date(2024, 12, 15), 1) == date(2025, 1, 15) and add_months(date(2024, 1, 15), -13) == date(2022, 12, 15) and add_months(date(2024, 2, 29), 12) == date(2025, 2, 28)
    assert months_between(date(2024, 1, 31), date(2024, 2, 29)) == 1 and months_between(date(2024, 1, 31), date(2024, 2, 28)) == 0 and months_between(date(2023, 1, 31), date(2023, 2, 28)) == 1
    assert months_between(date(2024, 1, 15), date(2025, 1, 14)) == 11 and months_between(date(2025, 1, 15), date(2024, 1, 15)) == -12 and months_between(date(2024, 1, 15), date(2024, 1, 15)) == 0 and months_between(date(2024, 3, 1), date(2024, 2, 1)) == -1
    assert describe(date(2020, 1, 1), date(2021, 3, 4)) == "1 year, 2 months, 3 days" and describe(date(2020, 1, 1), date(2020, 1, 1)) == "0 days" and describe(date(2020, 1, 1), date(2022, 1, 2)) == "2 years, 1 day"
    assert describe(date(2024, 1, 31), date(2024, 3, 1)) == "1 month, 1 day" and describe(date(2024, 1, 31), date(2024, 3, 30)) == "1 month, 30 days"
    with pytest.raises(ValueError):
        describe(date(2024, 1, 2), date(2024, 1, 1))
