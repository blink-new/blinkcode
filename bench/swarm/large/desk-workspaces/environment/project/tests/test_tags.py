import pytest

from desk import tickets, tags
from desk.db import connect

m = tags


def test_it_is_kept_changed_and_deleted():
    db = connect()
    tickets_ann_0 = tickets.create(db, title='title 0')
    one = m.create(db, ticket=tickets_ann_0["id"], word='word 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], word='word 7')["word"] == 'word 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_tags_can_do():
    db = connect()
    t = tickets.create(db, title="T")["id"]
    m.create(db, ticket=t, word="red")
    m.create(db, ticket=t, word="blue")
    m.create(db, ticket=t, word="blue")
    assert m.cloud(db)[0] == ("blue", 2)
    assert m.rename(db, "blue", " green ") == 2
    assert ("green", 2) in m.cloud(db)
    with pytest.raises(ValueError):
        m.rename(db, "green", " ")
