# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from measures.nutrition import *


def test_hidden():
    from fractions import Fraction as F
    foods = {"apple": {"kcal": 52, "carbs": 14, "protein": "0.3"}, "oil": {"kcal": 884, "fat": 100}, "water": {}}
    sums = nutrition({"apple": 150, "oil": 10, "water": 500}, foods)
    assert sums == {"kcal": F("166.4"), "carbs": 21, "protein": F("0.45"), "fat": 10} and all(isinstance(value, F) for value in sums.values())
    assert nutrition({}, foods) == {} and nutrition({"water": 5}, foods) == {}
    for bad in [{"pear": 1}, {"apple": -1}]:
        with pytest.raises(ValueError, match=next(iter(bad))):
            nutrition(bad, foods)
    half = per_portion(sums, 2)
    assert half["carbs"] == F(21, 2) and sums["carbs"] == 21
    assert label(half) == ["kcal 83", "carbs 10.5 g", "fat 5 g", "protein 0.2 g"] and label({"fat": F("0.04"), "salt": F("0.05"), "carbs": 0, "kcal": F(1, 2)}) == ["kcal 1", "carbs 0 g", "fat <0.1 g", "salt 0.1 g"] and label({}) == []
    with pytest.raises(ValueError):
        per_portion(sums, 0)
    assert energy(sums) == 21 * 4 + F("0.45") * 4 + 90 and energy({"fibre": 5}) == 10 and energy({}) == 0
    limits = {"protein": (50, None), "fat": (5, 70), "carbs": (None, "20.5"), "salt": (None, 6), "fibre": (F(1, 2), None)}
    assert fits(sums, limits) == ["carbs is 0.5 above 20.5", "fibre is 0.5 below 1/2", "protein is 49.6 below 50"] and fits({"fat": F("75.2")}, {"fat": (5, 70)}) == ["fat is 5.2 above 70"] and fits({"fat": F("70.01")}, {"fat": (5, 70)}) == ["fat is <0.1 above 70"] and fits({"fat": 70}, {"fat": (70, 70)}) == []
