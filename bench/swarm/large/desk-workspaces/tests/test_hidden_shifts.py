# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, teams, shifts
from desk.access import Access, Denied
from desk.db import connect

m = shifts
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_shifts():
    db = connect()
    one, other_one = m.create(db, ed, person='person 0', start=10, end=10), m.create(db, eve, person='person 1', start=20, end=20)
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, person='person 0', start=10, end=10)), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    other = teams.create(db, eve, name='name 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], team=other["id"])
    assert m.update(db, ed, one["id"], person='person 7')["person"] == 'person 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "shifts"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_shifts_can_do():
    db = connect()
    for who in (ann, eve):
        m.create(db, who, person="Zoe", start=500, end=600)
        m.create(db, who, person="Abe", start=550, end=650)
        assert m.on_duty(db, who, 599) == ["Abe", "Zoe"]
        assert m.on_duty(db, who, 600) == ["Abe"]
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "shifts" and e["user"] == "eve"}
    assert actions >= {'create'}
