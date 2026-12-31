# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, tickets, reminders
from desk.access import Access, Denied
from desk.db import connect

m = reminders
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_reminders():
    db = connect()
    tickets_ann_0 = tickets.create(db, ann, title='title 0')
    tickets_eve_1 = tickets.create(db, eve, title='title 1')
    one, other_one = m.create(db, ed, ticket=tickets_ann_0["id"], at=10), m.create(db, eve, ticket=tickets_eve_1["id"], at=20)
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, ticket=tickets_ann_0["id"], at=10)), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    other = tickets.create(db, eve, title='title 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], ticket=other["id"])
    assert m.update(db, ed, one["id"], at=80)["at"] == 80
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "reminders"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_reminders_can_do():
    db = connect()
    for who in (ann, eve):
        t = tickets.create(db, who, title="T")["id"]
        a = m.create(db, who, ticket=t, at=3)
        b = m.create(db, who, ticket=t, at=2)
        m.create(db, who, ticket=t, at=5)
        assert [r["at"] for r in m.due(db, who, 3)] == [2, 3]
        with pytest.raises(KeyError):
            m.finish(db, who, [a["id"], 999])
        assert len(m.due(db, who, 3)) == 2
        assert m.finish(db, who, [a["id"], b["id"]]) == 2
        assert m.due(db, who, 3) == []
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "reminders" and e["user"] == "eve"}
    assert actions >= {'finish', 'create'}
