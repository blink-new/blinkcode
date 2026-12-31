# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, webhooks
from desk.access import Access, Denied
from desk.db import connect

m = webhooks
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_webhooks():
    db = connect()
    one, other_one = m.create(db, ed, url='url 0', event='event 0'), m.create(db, eve, url='url 1', event='event 1')
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, url='url 0', event='event 0')), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    assert m.update(db, ed, one["id"], url='url 7')["url"] == 'url 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "webhooks"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_webhooks_can_do():
    db = connect()
    for who in (ann, eve):
        a = m.create(db, who, url="z.example", event="new")
        m.create(db, who, url="y.example", event="*")
        assert m.targets(db, who, "new") == ["y.example", "z.example"]
        assert [m.failed(db, who, a["id"]) for _ in range(3)] == [False, False, True]
        assert m.targets(db, who, "new") == ["y.example"]
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "webhooks" and e["user"] == "eve"}
    assert actions >= {'failed', 'create'}
