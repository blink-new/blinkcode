import pytest

from desk import tickets, surveys
from desk.db import connect

m = surveys


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, title='title 0')
    one = m.create(db, ticket=tickets_ann_0["id"], stars=3)
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], stars=4)["stars"] == 4
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_surveys_can_do():
    db = connect()
    for row in m.find(db):
        m.delete(db, row["id"])
    t = tickets.create(db, title="T")["id"]
    assert m.mean(db) is None
    assert [m.create(db, ticket=t, stars=n)["stars"] for n in (5, 4, 4)] == [5, 4, 4]
    assert m.mean(db) == 4.3
