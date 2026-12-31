import pytest

from desk import tickets, comments
from desk.db import connect

m = comments


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, title='title 0')
    one = m.create(db, ticket=tickets_ann_0["id"], text='text 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], author='author 7')["author"] == 'author 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_comments_can_do():
    db = connect()
    t = tickets.create(db, title="T")["id"]
    m.create(db, ticket=t, text="one")
    m.create(db, ticket=t, text="two", hidden=1)
    assert [c["text"] for c in m.thread(db, t)] == ["one"]
    assert [c["text"] for c in m.thread(db, t, all=True)] == ["one", "two"]
