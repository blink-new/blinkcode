import pytest

from records.recipe import *


def test_recipe():
    item = Recipe("seven", "s", 5)
    assert item.minutes == 5 and item.vegan is False and item.steps == []
    assert Recipe.from_dict(item.to_dict()) == item
