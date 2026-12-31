# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from records.employee import *


def test_hidden():
    import dataclasses
    one, two = Employee("seven", "b", 5), Employee(name="three", team="a", salary=9, remote=True, skills=["x"])
    assert dataclasses.is_dataclass(Employee) and [about.name for about in dataclasses.fields(Employee)] == ["name", "team", "salary", "remote", "skills"]
    one.skills.append("y")
    assert Employee("seven", "b", 5).skills == [] and one != Employee("seven", "b", 5)
    assert two.to_dict() == {"name": "three", "team": "a", "salary": 9, "remote": True, "skills": ["x"]} and Employee.from_dict(two.to_dict()) == two
    copied = two.to_dict()
    copied["skills"].append("z")
    assert two.skills == ["x"] and Employee.from_dict({"name": "three", "team": "a", "salary": 0}).remote is False
    given = ["p"]
    three = Employee("three", "a", 1, skills=given)
    given.append("q")
    assert three.skills == ["p"]
    changed = with_remote(one, True)
    assert changed.remote is True and one.remote is False and changed is not one and with_remote(one).remote is True
    changed.skills.append("w")
    assert one.skills == ["y"]
    for bad in [("seven", "b", "5"), ("seven", 5, 5), ("seven", "b", True), ("seven", "b", 5, 1), ("seven", "b", 5, True, ("x",)), (None, "b", 5)]:
        with pytest.raises(TypeError):
            Employee(*bad)
    with pytest.raises(ValueError):
        Employee("seven", "b", -1)
    with pytest.raises(TypeError):
        Employee.from_dict({"name": "seven"})
    with pytest.raises(ValueError, match="unknown: aa, zz"):
        Employee.from_dict({**two.to_dict(), "zz": 1, "aa": 2})
    assert total_salary([one, two, three]) == 15 and total_salary([]) == 0
    same = Employee("seven", "a", 9)
    found = by_team([one, three, two, same])
    assert list(found) == ["a", "b"] and found["b"] == [one] and found["a"] == sorted([two, same], key=lambda item: item.name) + [three] and by_team([]) == {}
