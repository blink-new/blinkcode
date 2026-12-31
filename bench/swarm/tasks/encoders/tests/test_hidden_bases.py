# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from encoders.bases import *


def test_hidden():
    assert encode58(b"") == "" and encode58(b"\0\0a") == "112g" and decode58("112g") == b"\0\0a" and encode58(b"\0") == "1" and decode58("") == b""
    for bad in ["0", "O", "I", "l", "a b"]:
        with pytest.raises(ValueError):
            decode58(bad)
    assert encode32(b"") == "" and encode32(b"f") == "CR" and encode32(b"\xff" * 5) == "ZZZZZZZZ" and encode32(b"\0") == "00"
    assert decode32("csqp-yrk1-e8") == b"foobar" and decode32("oO") == b"\0" and decode32("IL" + "0" * 6) == decode32("11000000") == bytes([8, 64, 0, 0, 0]) and decode32("") == b""
    for bad in ["U", "CS=", "C", "CRC", "CS", "CSQPYR", "0 0"]:
        with pytest.raises(ValueError):
            decode32(bad)
    import random
    source = random.Random(1)
    for size in range(60):
        data = source.randbytes(size)
        assert decode58(encode58(data)) == data and decode32(encode32(data)) == data
