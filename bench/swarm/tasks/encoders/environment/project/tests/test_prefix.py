import pytest

from encoders.prefix import *


def test_prefix():
    assert codes({"a": 1, "b": 2, "c": 2}) == {"a": "0", "b": "10", "c": "11"}
    assert decode(*encode("abracadabra")) == "abracadabra"
