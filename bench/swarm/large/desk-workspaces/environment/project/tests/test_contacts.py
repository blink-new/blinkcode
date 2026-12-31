import pytest

from desk import companies, contacts
from desk.db import connect

m = contacts


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, name='name 0', mail='mail 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_contacts_can_do():
    db = connect()
    a = m.create(db, name="A", mail="a@x")
    b = m.create(db, name="A.", mail="a@y", company=companies.create(db, name="Co")["id"])
    assert m.merge(db, a["id"], b["id"])["company"] == b["company"]
    assert len(m.find(db, mail="a@y")) == 0
    with pytest.raises(ValueError):
        m.merge(db, a["id"], a["id"])
    with pytest.raises(KeyError):
        m.merge(db, a["id"], b["id"])
