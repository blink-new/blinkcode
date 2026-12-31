import pytest

from desk import shifts
from desk.db import connect

m = shifts


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, person='person 0', start=10, end=10)
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], person='person 7')["person"] == 'person 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_shifts_can_do():
    db = connect()
    m.create(db, person="Zoe", start=500, end=600)
    m.create(db, person="Abe", start=550, end=650)
    assert m.on_duty(db, 599) == ["Abe", "Zoe"]
    assert m.on_duty(db, 600) == ["Abe"]
