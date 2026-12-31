# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from dates.workdays import *


def test_hidden():
    from datetime import date
    import time
    off = [date(2024, 5, 9), date(2024, 5, 9), date(2024, 5, 11), date(2024, 5, 20)]
    assert not is_workday(date(2024, 5, 4)) and is_workday(date(2024, 5, 9)) and not is_workday(date(2024, 5, 9), iter(off))
    assert add_workdays(date(2024, 5, 8), 1, iter(off)) == date(2024, 5, 10) and add_workdays(date(2024, 5, 8), 3, off) == date(2024, 5, 14)
    assert add_workdays(date(2024, 5, 4), 1) == date(2024, 5, 6) and add_workdays(date(2024, 5, 4), -1) == date(2024, 5, 3) and add_workdays(date(2024, 5, 6), -1) == date(2024, 5, 3)
    assert add_workdays(date(2024, 5, 4), 0) == date(2024, 5, 6) and add_workdays(date(2024, 5, 6), 0) == date(2024, 5, 6) and add_workdays(date(2024, 5, 18), 0, off) == date(2024, 5, 21)
    assert workdays_between(date(2024, 5, 6), date(2024, 5, 13), iter(off)) == 4 and workdays_between(date(2024, 5, 4), date(2024, 5, 6)) == 0
    assert workdays_between(date(2024, 5, 13), date(2024, 5, 6), off) == -4 and workdays_between(date(2024, 5, 6), date(2024, 5, 6)) == 0
    assert workdays_between(date(2024, 5, 9), date(2024, 5, 10), off) == 0 and workdays_between(date(2024, 5, 8), date(2024, 5, 9), off) == 1
    for start in range(1, 15):
        for size in range(0, 17):
            a = date(2024, 5, start)
            b = date.fromordinal(a.toordinal() + size)
            slow = sum(is_workday(date.fromordinal(n), off) for n in range(a.toordinal(), b.toordinal()))
            assert workdays_between(a, b, off) == slow
    begin = time.perf_counter()
    assert workdays_between(date(1950, 1, 1), date(2050, 1, 1)) == 26090
    assert time.perf_counter() - begin < 0.1
