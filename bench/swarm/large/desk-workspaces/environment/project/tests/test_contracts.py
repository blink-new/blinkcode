import pytest

from desk import companies, contracts
from desk.db import connect

m = contracts


def test_it_is_kept_changed_and_deleted():
    db = connect()
    companies_ann_0 = companies.create(db, name='name 0')
    one = m.create(db, company=companies_ann_0["id"], plan='plan 0', begins='begins 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], plan='plan 7')["plan"] == 'plan 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_contracts_can_do():
    db = connect()
    c = companies.create(db, name="C")["id"]
    m.create(db, company=c, plan="old", begins="2023-01-01", ends="2023-12-31")
    m.create(db, company=c, plan="new", begins="2024-01-01")
    assert m.current(db, c, "2023-12-31")["plan"] == "old"
    assert m.current(db, c, "2024-06-01")["plan"] == "new"
    assert m.current(db, c, "2022-01-01") is None
