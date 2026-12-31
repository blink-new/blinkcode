import pytest

from desk import companies, invoices
from desk.db import connect

m = invoices


def test_it_is_kept_changed_and_deleted():
    db = connect()
    companies_ann_0 = companies.create(db, name='name 0')
    one = m.create(db, company=companies_ann_0["id"], cents=10)
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], cents=80)["cents"] == 80
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_invoices_can_do():
    db = connect()
    c = companies.create(db, name="C")["id"]
    a = m.create(db, company=c, cents=1000)
    m.create(db, company=c, cents=500)
    assert m.pay(db, a["id"], 300)["paid"] == 300
    assert m.open_sum(db, c) == 1200
    with pytest.raises(ValueError):
        m.pay(db, a["id"], 701)
    with pytest.raises(ValueError):
        m.pay(db, a["id"], 0)
    assert m.open_sum(db) >= 1200
