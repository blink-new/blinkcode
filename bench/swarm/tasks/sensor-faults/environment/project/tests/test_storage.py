import pytest

from station.storage import *


def test_storage():
    from datetime import UTC, date, datetime
    storage = Storage()
    storage.put(datetime(2024, 5, 1, 12, tzinfo=UTC), 5)
    assert storage.days() == [date(2024, 5, 1)] and storage.extremes(date(2024, 5, 1)) == (5, 5)
