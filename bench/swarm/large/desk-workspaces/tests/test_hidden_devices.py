# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, contacts, devices
from desk.access import Access, Denied
from desk.db import connect

m = devices
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_devices():
    db = connect()
    one, other_one = m.create(db, ed, serial='serial 0'), m.create(db, eve, serial='serial 1')
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, serial='serial 0')), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    other = contacts.create(db, eve, name='name 3', mail='mail 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], contact=other["id"])
    assert m.update(db, ed, one["id"], serial='serial 7')["serial"] == 'serial 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "devices"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_devices_can_do():
    db = connect()
    for who in (ann, eve):
        p = contacts.create(db, who, name="P", mail="p@x")["id"]
        a = m.create(db, who, serial="S")
        assert m.hand_over(db, who, a["id"], p)["contact"] == p
        assert m.hand_over(db, who, a["id"], None)["contact"] is None
        with pytest.raises(ValueError):
            m.hand_over(db, who, a["id"], 999)
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "devices" and e["user"] == "eve"}
    assert actions >= {'hand_over', 'create'}
