# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from encoders.ciphers import *


def test_hidden():
    assert shift("Zebra-é1", -27) == "Ydaqz-é1" and shift("abc", 0) == "abc" and shift("a", 2600001) == "b"
    assert vigenere("ATTACK at dawn", "Lemon") == "LXFOPV ef rnhr" and vigenere("LXFOPV ef rnhr", "lemon", back=True) == "ATTACK at dawn"
    for bad in ["", "a1", "a b", "é"]:
        with pytest.raises(ValueError):
            vigenere("x", bad)
    assert vigenere("é a", "b") == "é b"
    assert rail("WEAREDISCOVEREDFLEEATONCE", 3) == "WECRLTEERDSOEEFEAOCAIVDEN" and unrail("WECRLTEERDSOEEFEAOCAIVDEN", 3) == "WEAREDISCOVEREDFLEEATONCE"
    assert rail("abc", 1) == "abc" and rail("abcd", 2) == "acbd" and rail("abc", 9) == "abc" and rail("", 3) == ""
    assert all(unrail(rail("hello there, you", n), n) == "hello there, you" for n in range(1, 20))
    for call in (rail, unrail):
        with pytest.raises(ValueError):
            call("abc", 0)
    assert morse(" Hi\n 42 ") == ".... .. / ....- ..---" and unmorse(".... .. / ....- ..---") == "HI 42" and morse("") == "" and unmorse("") == ""
    for call, bad in [(morse, "a!"), (unmorse, "......"), (unmorse, ".-  .-")]:
        with pytest.raises(ValueError):
            call(bad)
