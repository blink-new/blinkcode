# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, contacts, teams, tickets
from desk.access import Access, Denied
from desk.db import connect

m = tickets
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_tickets():
    db = connect()
    one, other_one = m.create(db, ed, title='title 0'), m.create(db, eve, title='title 1')
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, title='title 0')), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    other = contacts.create(db, eve, name='name 3', mail='mail 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], contact=other["id"])
    other = teams.create(db, eve, name='name 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], team=other["id"])
    assert m.update(db, ed, one["id"], title='title 7')["title"] == 'title 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "tickets"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_tickets_can_do():
    db = connect()
    for who in (ann, eve):
        a = m.create(db, who, title="A")
        m.create(db, who, title="B")
        with pytest.raises(ValueError):
            m.move(db, who, a["id"], "waiting")
        assert m.move(db, who, a["id"], "open")["state"] == "open"
        assert m.counts(db, who)["open"] == 1 and m.counts(db, who)["new"] >= 1
        with pytest.raises(KeyError):
            m.move(db, who, 999, "open")
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "tickets" and e["user"] == "eve"}
    assert actions >= {'move', 'create'}
