import pytest

from desk import tickets, reminders
from desk.db import connect

m = reminders


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, title='title 0')
    one = m.create(db, ticket=tickets_ann_0["id"], at=10)
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], at=80)["at"] == 80
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_reminders_can_do():
    db = connect()
    t = tickets.create(db, title="T")["id"]
    a = m.create(db, ticket=t, at=3)
    b = m.create(db, ticket=t, at=2)
    m.create(db, ticket=t, at=5)
    assert [r["at"] for r in m.due(db, 3)] == [2, 3]
    with pytest.raises(KeyError):
        m.finish(db, [a["id"], 999])
    assert len(m.due(db, 3)) == 2
    assert m.finish(db, [a["id"], b["id"]]) == 2
    assert m.due(db, 3) == []
