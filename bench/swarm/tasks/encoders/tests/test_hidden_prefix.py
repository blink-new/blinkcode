# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from encoders.prefix import *


def test_hidden():
    def size(counts):
        return sum(counts[symbol] * length for symbol, length in lengths(counts).items())
    assert size({"a": 5, "b": 9, "c": 12, "d": 13, "e": 16, "f": 45}) == 224 and size({"a": 1, "b": 1, "c": 1, "d": 1}) == 8 and size({"a": 1, "b": 1, "c": 2, "d": 3, "e": 5, "f": 8}) == 45
    assert lengths({"x": 7}) == {"x": 1} and lengths({}) == {} and lengths({"x": 7, "y": 0}) == {"x": 1} and lengths({"x": 1, "y": 100}) == {"x": 1, "y": 1}
    assert codes({"d": 4, "c": 4, "b": 1, "a": 2, "e": 4}) == {"b": "0", "a": "10", "c": "1100", "d": "1101", "e": "1110"} and codes({}) == {} and codes({"z": 3}) == {"z": "000"}
    for bad in [{"a": 1, "b": 1, "c": 1}, {"a": 1, "b": 2, "c": 2, "d": 9}, {"a": 0}]:
        with pytest.raises(ValueError):
            codes(bad)
    found, bits = encode("mississippi river")
    assert len(bits) == size({letter: "mississippi river".count(letter) for letter in "misp rve"})
    for text in ["", "aaaa", "ab", "hello, wörld\n" * 3]:
        assert decode(*encode(text)) == text
    for lengths_, bits in [({"a": 2, "b": 2}, "11"), ({"a": 1, "b": 2, "c": 2}, "01"), ({}, "0"), ({"a": 2}, "1000")]:
        with pytest.raises(ValueError):
            decode(lengths_, bits)
