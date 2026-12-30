# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from games.codes import *


def test_hidden():
    assert judge("AABC", "DAAA") == (1, 1) and judge("ABCD", "DCBA") == (0, 4) and judge("AAAB", "BAAA") == (2, 2) and judge("", "") == (0, 0) and judge("ABBB", "BAAA") == (0, 2)
    with pytest.raises(ValueError):
        judge("AB", "A")
    assert len(possible("ABCDEF", 4, [])) == 1296 and possible("BA", 1, []) == ["A", "B"] and possible("AB", 2, [("AB", (0, 1))]) == [] and len(possible("ABCDEF", 4, [("AABB", (1, 1))])) == 208
    assert next_guess("AB", 2, []) == "AA" and next_guess("ABC", 2, [("AB", (0, 1))]) == "BC"
    with pytest.raises(ValueError):
        next_guess("AB", 2, [("AB", (0, 1))])
    import time
    begin = time.perf_counter()
    assert next_guess("ABCDEF", 4, [("AABB", (1, 0))]) in possible("ABCDEF", 4, [("AABB", (1, 0))])
    assert time.perf_counter() - begin < 10
    guesses = play("ABCDEF", "FEDC")
    assert guesses[0] == "AABB" and guesses[-1] == "FEDC" and len(guesses) <= 7 and len(set(guesses)) == len(guesses)
    assert play("AB", "BBB")[0] == "ABB" and play("A", "AAA") == ["AAA"] and play("ABC", "AAB")[-1] == "AAB"
    with pytest.raises(ValueError):
        play("AB", "AC")
