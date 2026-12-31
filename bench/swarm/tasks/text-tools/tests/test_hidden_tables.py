# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from texttools.tables import *


def test_hidden():
    assert render([["a", 1], ["bb", 22]], ["n", "count"], "lr") == "n   count\n--  -----\na       1\nbb     22"
    assert render([[None, "x"], ["y"]]) == "   x\ny"
    assert render([["ab"], ["abcde"]], align="c") == " ab\nabcde"
    assert render([["a", "b"], ["ccc", "d"]], align="cc") == " a   b\nccc  d"
    assert render([]) == ""
    assert render([], ["one", "two"]) == "one  two\n---  ---"
    assert render([[1, 2, 3]], ["a"]) == "a\n-  -  -\n1  2  3"
    assert render([[0, False]]) == "0  False"
    with pytest.raises(ValueError):
        render([["a"]], align="x")
