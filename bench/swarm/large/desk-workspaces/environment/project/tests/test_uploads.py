import pytest

from desk import tickets, uploads
from desk.db import connect

m = uploads


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, title='title 0')
    one = m.create(db, ticket=tickets_ann_0["id"], name='name 0', bytes=10)
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_uploads_can_do():
    db = connect()
    t = tickets.create(db, title="T")["id"]
    before = m.room(db)
    m.create(db, ticket=t, name="f", bytes=9_000_000)
    assert m.room(db) == before - 9_000_000
    assert m.create(db, ticket=t, name="g", bytes=9_000_000)["bytes"] == 9_000_000
    assert m.room(db) == 0
