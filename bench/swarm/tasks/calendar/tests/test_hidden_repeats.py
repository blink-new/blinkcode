# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from dates.repeats import *


def test_hidden():
    from datetime import date
    d = lambda text: [date.fromisoformat(day) for day in text.split()]
    assert occurrences("FREQ=WEEKLY;BYDAY=FR,MO", date(2024, 1, 3), 3) == d("2024-01-05 2024-01-08 2024-01-12")
    assert occurrences("INTERVAL=2;FREQ=WEEKLY;BYDAY=MO,WE", date(2024, 1, 3), 4) == d("2024-01-03 2024-01-15 2024-01-17 2024-01-29")
    assert occurrences("FREQ=WEEKLY", date(2024, 1, 3), 2) == d("2024-01-03 2024-01-10")
    assert occurrences("FREQ=MONTHLY", date(2024, 1, 31), 4) == d("2024-01-31 2024-03-31 2024-05-31 2024-07-31")
    assert occurrences("FREQ=MONTHLY;INTERVAL=5", date(2023, 11, 30), 3) == d("2023-11-30 2024-04-30 2024-09-30")
    assert occurrences("FREQ=YEARLY", date(2024, 2, 29), 3) == d("2024-02-29 2028-02-29 2032-02-29")
    assert occurrences("FREQ=DAILY;INTERVAL=10;COUNT=3", date(2024, 1, 1), 99) == d("2024-01-01 2024-01-11 2024-01-21")
    assert occurrences("FREQ=DAILY;UNTIL=20240103", date(2024, 1, 1), 99) == d("2024-01-01 2024-01-02 2024-01-03") and occurrences("FREQ=DAILY;UNTIL=20231231", date(2024, 1, 1), 9) == []
    assert occurrences("FREQ=WEEKLY;BYDAY=MO;COUNT=2", date(2024, 1, 3), 9) == d("2024-01-08 2024-01-15") and occurrences("FREQ=DAILY", date(2024, 1, 1), 0) == []
    for bad in ["", "FREQ=HOURLY", "INTERVAL=2", "FREQ=DAILY;COUNT=0", "FREQ=DAILY;INTERVAL=-1", "FREQ=DAILY;COUNT=2;UNTIL=20240101", "FREQ=DAILY;BYDAY=MO", "FREQ=WEEKLY;BYDAY=XX", "FREQ=DAILY;FREQ=DAILY", "FREQ=DAILY;UNTIL=20241301", "FREQ=DAILY;X=1", "FREQ=DAILY;"]:
        with pytest.raises(ValueError):
            occurrences(bad, date(2024, 1, 1), 1)
