# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from dates.sheets import *


def test_hidden():
    from datetime import date
    assert month_sheet(2021, 2) == "    February 2021\nMo Tu We Th Fr Sa Su\n 1  2  3  4  5  6  7\n 8  9 10 11 12 13 14\n15 16 17 18 19 20 21\n22 23 24 25 26 27 28"
    sunday = month_sheet(2024, 6, first=6).splitlines()
    assert sunday[0] == "      June 2024" and sunday[1] == "Su Mo Tu We Th Fr Sa" and sunday[2] == " " * 19 + "1" and sunday[3].startswith(" 2  3") and sunday[-1] == "30" and len(sunday) == 8
    assert month_sheet(2024, 9).splitlines()[0] == "   September 2024" and all(line == line.rstrip() for line in month_sheet(2024, 9).splitlines())
    assert week_number(date(2021, 1, 3)) == (2020, 53) and week_number(date(2024, 12, 30)) == (2025, 1) and week_number(date(2024, 5, 1)) == (2024, 18)
    assert week_days(2020, 53) == [date(2020, 12, 28 + at) for at in range(4)] + [date(2021, 1, at) for at in (1, 2, 3)]
    for bad in [(2021, 53), (2021, 0)]:
        with pytest.raises(ValueError):
            week_days(*bad)
    assert quarter(date(2024, 12, 31)) == (2024, 4) and quarter(date(2024, 9, 30), 10) == (2024, 4) and quarter(date(2024, 10, 1), 10) == (2025, 1) and quarter(date(2024, 4, 1), 4) == (2025, 1) and quarter(date(2024, 3, 31), 4) == (2024, 4)
