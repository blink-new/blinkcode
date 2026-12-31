import pytest

from desk import contacts, devices
from desk.db import connect

m = devices


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, serial='serial 0')
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], serial='serial 7')["serial"] == 'serial 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_devices_can_do():
    db = connect()
    p = contacts.create(db, name="P", mail="p@x")["id"]
    a = m.create(db, serial="S")
    assert m.hand_over(db, a["id"], p)["contact"] == p
    assert m.hand_over(db, a["id"], None)["contact"] is None
    with pytest.raises(ValueError):
        m.hand_over(db, a["id"], 999)
