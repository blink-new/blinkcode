import pytest

from desk import views
from desk.db import connect

m = views


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, owner='owner 0', name='name 0', query='query 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], owner='owner 7')["owner"] == 'owner 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_views_can_do():
    db = connect()
    a = m.create(db, owner="ann", name="Mine", query="q")
    assert m.share(db, a["id"], "bo")["name"] == "Mine"
    assert m.share(db, a["id"], "bo")["name"] == "Mine 2"
    assert len(m.find(db, owner="bo")) == 2
