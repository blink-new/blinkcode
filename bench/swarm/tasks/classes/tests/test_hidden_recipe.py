# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from records.recipe import *


def test_hidden():
    import dataclasses
    one, two = Recipe("seven", "b", 5), Recipe(title="three", cook="a", minutes=9, vegan=True, steps=["x"])
    assert dataclasses.is_dataclass(Recipe) and [about.name for about in dataclasses.fields(Recipe)] == ["title", "cook", "minutes", "vegan", "steps"]
    one.steps.append("y")
    assert Recipe("seven", "b", 5).steps == [] and one != Recipe("seven", "b", 5)
    assert two.to_dict() == {"title": "three", "cook": "a", "minutes": 9, "vegan": True, "steps": ["x"]} and Recipe.from_dict(two.to_dict()) == two
    copied = two.to_dict()
    copied["steps"].append("z")
    assert two.steps == ["x"] and Recipe.from_dict({"title": "three", "cook": "a", "minutes": 0}).vegan is False
    given = ["p"]
    three = Recipe("three", "a", 1, steps=given)
    given.append("q")
    assert three.steps == ["p"]
    changed = with_vegan(one, True)
    assert changed.vegan is True and one.vegan is False and changed is not one and with_vegan(one).vegan is True
    changed.steps.append("w")
    assert one.steps == ["y"]
    for bad in [("seven", "b", "5"), ("seven", 5, 5), ("seven", "b", True), ("seven", "b", 5, 1), ("seven", "b", 5, True, ("x",)), (None, "b", 5)]:
        with pytest.raises(TypeError):
            Recipe(*bad)
    with pytest.raises(ValueError):
        Recipe("seven", "b", -1)
    with pytest.raises(TypeError):
        Recipe.from_dict({"title": "seven"})
    with pytest.raises(ValueError, match="unknown: aa, zz"):
        Recipe.from_dict({**two.to_dict(), "zz": 1, "aa": 2})
    assert total_minutes([one, two, three]) == 15 and total_minutes([]) == 0
    same = Recipe("seven", "a", 9)
    found = by_cook([one, three, two, same])
    assert list(found) == ["a", "b"] and found["b"] == [one] and found["a"] == sorted([two, same], key=lambda item: item.title) + [three] and by_cook([]) == {}
