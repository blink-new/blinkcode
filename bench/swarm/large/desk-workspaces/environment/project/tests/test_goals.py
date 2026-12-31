import pytest

from desk import teams, goals
from desk.db import connect

m = goals


def test_it_is_kept_changed_and_deleted():
    db = connect()
    one = m.create(db, name='name 0', wanted=10)
    assert m.get(db, one["id"]) == one and m.find(db) == [one]
    assert m.update(db, one["id"], name='name 7')["name"] == 'name 7'
    m.delete(db, one["id"])
    with pytest.raises(KeyError):
        m.get(db, one["id"])
    with pytest.raises(ValueError):
        m.create(db, nonsense=1)


def test_what_only_goals_can_do():
    db = connect()
    t = teams.create(db, name="T")["id"]
    m.create(db, name="G", wanted=30, reached=10, team=t)
    m.create(db, name="H", wanted=3, reached=10, team=t)
    m.create(db, name="I", wanted=3)
    assert m.progress(db, t) == {"G": 33, "H": 100}
    assert m.progress(db)["I"] == 0
