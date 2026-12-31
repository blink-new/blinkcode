import pytest

from desk import teams
from desk.db import connect

m = teams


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


def test_what_only_teams_can_do():
    db = connect()
    m.create(db, name="Z", size=900)
    m.create(db, name="Y", size=900)
    assert m.largest(db)["name"] == "Y"
