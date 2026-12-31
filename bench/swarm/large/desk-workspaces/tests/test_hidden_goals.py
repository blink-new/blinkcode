# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, teams, goals
from desk.access import Access, Denied
from desk.db import connect

m = goals
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_goals():
    db = connect()
    one, other_one = m.create(db, ed, name='name 0', wanted=10), m.create(db, eve, name='name 1', wanted=20)
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, name='name 0', wanted=10)), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    other = teams.create(db, eve, name='name 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], team=other["id"])
    assert m.update(db, ed, one["id"], name='name 7')["name"] == 'name 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "goals"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_goals_can_do():
    db = connect()
    for who in (ann, eve):
        t = teams.create(db, who, name="T")["id"]
        m.create(db, who, name="G", wanted=30, reached=10, team=t)
        m.create(db, who, name="H", wanted=3, reached=10, team=t)
        m.create(db, who, name="I", wanted=3)
        assert m.progress(db, who, t) == {"G": 33, "H": 100}
        assert m.progress(db, who)["I"] == 0
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "goals" and e["user"] == "eve"}
    assert actions >= {'create'}
