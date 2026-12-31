import pytest

from desk import tickets
from desk.db import connect

m = tickets


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, title='title 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], title='title 7')["title"] == 'title 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_tickets_can_do():
    db = connect()
    a = m.create(db, title="A")
    m.create(db, title="B")
    with pytest.raises(ValueError):
        m.move(db, a["id"], "waiting")
    assert m.move(db, a["id"], "open")["state"] == "open"
    assert m.counts(db)["open"] == 1 and m.counts(db)["new"] >= 1
    with pytest.raises(KeyError):
        m.move(db, 999, "open")
