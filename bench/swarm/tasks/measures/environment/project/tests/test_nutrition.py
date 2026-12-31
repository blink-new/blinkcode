import pytest

from measures.nutrition import *


def test_nutrition():
    foods = {"apple": {"kcal": 52, "carbs": 14}}
    assert nutrition({"apple": 200}, foods) == {"kcal": 104, "carbs": 28}
    assert label({"kcal": 104, "carbs": 28}) == ["kcal 104", "carbs 28 g"]
