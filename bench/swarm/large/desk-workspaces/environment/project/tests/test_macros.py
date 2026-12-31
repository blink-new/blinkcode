import pytest

from desk import macros
from desk.db import connect

m = macros


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, name='name 0', text='text 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_macros_can_do():
    db = connect()
    a = m.create(db, name="M", text="Hi {who}")
    assert m.use(db, a["id"], who="Bo") == "Hi Bo"
    assert m.get(db, a["id"])["used"] == 1
    with pytest.raises(ValueError):
        m.use(db, a["id"])
    assert m.get(db, a["id"])["used"] == 1
