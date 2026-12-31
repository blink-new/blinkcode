# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, views
from desk.access import Access, Denied
from desk.db import connect

m = views
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_views():
    db = connect()
    one, other_one = m.create(db, ed, owner='owner 0', name='name 0', query='query 0'), m.create(db, eve, owner='owner 1', name='name 1', query='query 1')
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, owner='owner 0', name='name 0', query='query 0')), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    assert m.update(db, ed, one["id"], owner='owner 7')["owner"] == 'owner 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "views"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_views_can_do():
    db = connect()
    for who in (ann, eve):
        a = m.create(db, who, owner="ann", name="Mine", query="q")
        assert m.share(db, who, a["id"], "bo")["name"] == "Mine"
        assert m.share(db, who, a["id"], "bo")["name"] == "Mine 2"
        assert len(m.find(db, who, owner="bo")) == 2
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "views" and e["user"] == "eve"}
    assert actions >= {'create'}
