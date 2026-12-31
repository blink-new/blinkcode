import pytest

from desk import companies
from desk.db import connect

m = companies


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, name='name 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_companies_can_do():
    db = connect()
    m.create(db, name="Two", domain="Two.example")
    assert m.by_domain(db, "x@two.EXAMPLE")["name"] == "Two"
    assert m.by_domain(db, "x@none") is None
