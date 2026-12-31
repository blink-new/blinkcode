import pytest

from desk import articles
from desk.db import connect

m = articles


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, title='title 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], title='title 7')["title"] == 'title 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_articles_can_do():
    db = connect()
    a = m.create(db, title="Zebra", body="about apples")
    b = m.create(db, title="Zapple")
    c = m.create(db, title="Zapples", body="x")
    assert m.publish(db, a["id"])["public"] == 1
    with pytest.raises(ValueError):
        m.publish(db, b["id"])
    assert m.publish(db, c["id"])["public"] == 1
    assert [x["title"] for x in m.search(db, "APPLE")] == ["Zapples", "Zebra"]
