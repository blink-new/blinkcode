# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from planning.projects import *


def test_hidden():
    house = {"roof": (3, ["walls"]), "walls": (4, ["base"]), "base": (2, []), "garden": (3, []), "paint": (1, ["roof", "garden"])}
    assert plan(house) == {"base": (0, 2, 0), "walls": (2, 6, 0), "roof": (6, 9, 0), "garden": (0, 3, 6), "paint": (9, 10, 0)} and critical(house) == ["base", "walls", "roof", "paint"]
    assert plan({}) == {} and critical({}) == [] and plan({"x": (0, [])}) == {"x": (0, 0, 0)} and with_people({}, 1) == {}
    for call in (plan, critical, lambda tasks: with_people(tasks, 1)):
        for bad in [{"a": (1, ["b"]), "b": (1, ["a"])}, {"a": (1, ["zz"])}, {"a": (-1, [])}]:
            with pytest.raises(ValueError):
                call(bad)
    assert with_people(house, 2) == {"base": (0, 2, 0), "garden": (0, 3, 1), "walls": (2, 6, 0), "roof": (6, 9, 0), "paint": (9, 10, 0)}
    assert with_people(house, 1) == {"base": (0, 2, 0), "walls": (2, 6, 0), "garden": (6, 9, 0), "roof": (9, 12, 0), "paint": (12, 13, 0)}
    many = {name: (length, []) for name, length in [("a", 3), ("b", 5), ("c", 2), ("d", 2)]}
    assert with_people(many, 2) == {"b": (0, 5, 0), "a": (0, 3, 1), "c": (3, 5, 1), "d": (5, 7, 0)}
    with pytest.raises(ValueError):
        with_people(many, 0)
    late = {"a": (5, []), "b": (1, []), "c": (1, ["a"])}
    assert with_people(late, 2)["c"] == (5, 6, 0)
