# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from desk import audit, companies, locations
from desk.access import Access, Denied
from desk.db import connect

m = locations
ann, eve = Access("ann", 1, "admin"), Access("eve", 2, "admin")
ed, vic = Access("ed", 1, "editor"), Access("vic", 1, "viewer")


def test_locations():
    db = connect()
    companies_ann_0 = companies.create(db, ann, name='name 0')
    companies_eve_1 = companies.create(db, eve, name='name 1')
    one, other_one = m.create(db, ed, company=companies_ann_0["id"], city='city 0'), m.create(db, eve, company=companies_eve_1["id"], city='city 1')
    assert one["workspace"] == 1 and other_one["workspace"] == 2
    assert m.find(db, vic) == [one] and m.find(db, eve) == [other_one] and m.get(db, vic, one["id"]) == one
    for call in (m.get, m.update, m.delete):
        with pytest.raises(KeyError):
            call(db, eve, one["id"])
    assert m.get(db, ann, one["id"]) == one
    for who, call in ((vic, lambda: m.create(db, vic, company=companies_ann_0["id"], city='city 0')), (vic, lambda: m.update(db, vic, one["id"])), (ed, lambda: m.delete(db, ed, one["id"]))):
        with pytest.raises(Denied):
            call()
    other = companies.create(db, eve, name='name 3')
    with pytest.raises(ValueError):
        m.update(db, ann, one["id"], company=other["id"])
    assert m.update(db, ed, one["id"], city='city 7')["city"] == 'city 7'
    assert m.get(db, eve, other_one["id"]) == other_one
    m.delete(db, ann, one["id"])
    done = [(e["user"], e["action"], e["item"]) for e in audit.entries(db, ann, 1000) if e["resource"] == "locations"]
    assert done == [("ann", "delete", one["id"]), ("ed", "update", one["id"]), ("ed", "create", one["id"])]


def test_what_only_locations_can_do():
    db = connect()
    for who in (ann, eve):
        c = companies.create(db, who, name="C")["id"]
        m.create(db, who, company=c, city="Ulm")
        m.create(db, who, company=c, city="Ulm")
        m.create(db, who, company=companies.create(db, who, name="D")["id"], city="Ulm")
        assert m.cities(db, who)["Ulm"] == 2
    actions = {e["action"] for e in audit.entries(db, eve, 1000) if e["resource"] == "locations" and e["user"] == "eve"}
    assert actions >= {'create'}
