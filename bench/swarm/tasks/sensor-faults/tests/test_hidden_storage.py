# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.storage import *


def test_hidden():
    from datetime import UTC, date, datetime, timedelta, timezone
    storage, east = Storage(), timezone(timedelta(hours=9))
    def at(day, hour, minute=0, zone=UTC):
        return datetime(2024, 5, day, hour, minute, tzinfo=zone)
    for time, value in [(at(2, 0), 7), (at(1, 23, 59), 3), (at(2, 8, 30, east), 4), (at(2, 0), 8), (at(2, 5), -1), (at(4, 1), 0)]:
        storage.put(time, value)
    assert storage.days() == [date(2024, 5, 1), date(2024, 5, 2), date(2024, 5, 4)]
    assert storage.between(at(1, 0), at(2, 0)) == [(at(1, 23, 30), 4), (at(1, 23, 59), 3)] and storage.between(at(2, 0), at(3, 0)) == [(at(2, 0), 8), (at(2, 5), -1)]
    whole = storage.between(at(1, 0), at(9, 0))
    assert [value for _, value in whole] == [4, 3, 8, -1, 0] and all(time.utcoffset() == timedelta(0) for time, _ in whole) and storage.between(at(2, 8, 30, east), at(2, 9, 0, east)) == [(at(1, 23, 30), 4), (at(1, 23, 59), 3)] and storage.between(at(2, 5), at(2, 5)) == []
    assert storage.extremes(date(2024, 5, 1)) == (3, 4) and storage.extremes(date(2024, 5, 2)) == (-1, 8) and storage.extremes(date(2024, 5, 3)) is None
    with pytest.raises(ValueError):
        storage.put(datetime(2024, 5, 1), 1)
    assert storage.forget_before(date(2024, 5, 2)) == 2 and storage.days() == [date(2024, 5, 2), date(2024, 5, 4)] and storage.forget_before(date(2024, 5, 2)) == 0
