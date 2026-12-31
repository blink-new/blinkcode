# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from measures.amounts import *


def test_hidden():
    from fractions import Fraction as F
    for text, wanted in {
        "2 eggs": (2, 2, "eggs"), " 1/2 cup sugar ": (F(1, 2), F(1, 2), "cup sugar"), "1½ l milk": (F(3, 2), F(3, 2), "l milk"), "½ onion": (F(1, 2), F(1, 2), "onion"), "0.5 kg flour": (F(1, 2), F(1, 2), "kg flour"), "2-3 apples": (2, 3, "apples"),
        "2 to 3 apples": (2, 3, "apples"), "1/2 - 3/4 l": (F(1, 2), F(3, 4), "l"), "1 1/2–2 tsp": (F(3, 2), 2, "tsp"), "salt": (None, None, "salt"), "": (None, None, ""), "3": (3, 3, ""), "200g butter": (200, 200, "g butter"), "2 tomatoes": (2, 2, "tomatoes"), "1 ⅔ cup": (F(5, 3), F(5, 3), "cup"), "½-¾ cup": (F(1, 2), F(3, 4), "cup"), "a 1/2": (None, None, "a 1/2"),
    }.items():
        assert parse(text) == wanted, text
    for bad in ["3-2 apples", "1/0 cup", "1/2/3 cup", "1.2.3 l"]:
        with pytest.raises(ValueError):
            parse(bad)
    for value, wanted in [(0, "0"), (3, "3"), (F(1, 2), "½"), (F(7, 3), "2⅓"), (F(1, 100), "⅛"), (F(3, 100) + 2, "2"), (F(97, 100), "1"), (F(1, 16) + 1, "1⅛"), (F(15, 16), "1"), (F(35, 100), "⅓"), (F(355, 1000), "⅜"), (F(21, 2), "11"), (F(104, 10), "10"), (F(995, 100), "10"), (F(5, 16), "⅓"), (F(19, 2), "9½"), (12, "12"), (F(3, 16), "¼")]:
        assert show(value) == wanted, value
    with pytest.raises(ValueError):
        show(-1)
    assert show_range(2, 3) == "2–3" and show_range(F(1, 2), F(51, 100)) == "½" and show_range(F(1, 2), 1) == "½–1"
