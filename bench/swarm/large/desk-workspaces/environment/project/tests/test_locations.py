import pytest

from desk import companies, locations
from desk.db import connect

m = locations


def test_it_is_kept_changed_and_deleted():
    db = connect()
    companies_ann_0 = companies.create(db, name='name 0')
    one = m.create(db, company=companies_ann_0["id"], city='city 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], city='city 7')["city"] == 'city 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_locations_can_do():
    db = connect()
    c = companies.create(db, name="C")["id"]
    m.create(db, company=c, city="Ulm")
    m.create(db, company=c, city="Ulm")
    m.create(db, company=companies.create(db, name="D")["id"], city="Ulm")
    assert m.cities(db)["Ulm"] == 2
