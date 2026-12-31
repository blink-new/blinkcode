import pytest

from desk import teams, holidays
from desk.db import connect

m = holidays


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, day='day 0', name='name 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], day='day 7')["day"] == 'day 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_holidays_can_do():
    db = connect()
    t = teams.create(db, name="T")["id"]
    m.create(db, day="2024-05-01", name="May", team=t)
    m.create(db, day="2024-12-25", name="Xmas")
    assert m.is_free(db, "2024-05-01", t)
    assert not m.is_free(db, "2024-05-01", t + 1)
    assert m.is_free(db, "2024-12-25", t + 1)
    assert not m.is_free(db, "2024-05-02", t)
