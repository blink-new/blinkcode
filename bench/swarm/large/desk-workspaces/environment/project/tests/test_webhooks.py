import pytest

from desk import webhooks
from desk.db import connect

m = webhooks


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, url='url 0', event='event 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], url='url 7')["url"] == 'url 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_webhooks_can_do():
    db = connect()
    a = m.create(db, url="z.example", event="new")
    m.create(db, url="y.example", event="*")
    assert m.targets(db, "new") == ["y.example", "z.example"]
    assert [m.failed(db, a["id"]) for _ in range(3)] == [False, False, True]
    assert m.targets(db, "new") == ["y.example"]
