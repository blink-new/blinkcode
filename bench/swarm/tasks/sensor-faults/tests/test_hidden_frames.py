# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.frames import *


def test_hidden():
    reader, data = Reader(), b"xx" + build(b"one") + b"noise" + build(b"") + build(bytes(range(200)))
    assert reader.feed(data) == [b"one", b"", bytes(range(200))]
    assert [payload for byte in data for payload in reader.feed([byte])] == [b"one", b"", bytes(range(200))]
    wrong = bytearray(build(b"bad"))
    wrong[3] ^= 1
    assert reader.feed(bytes(wrong)) == [] and reader.feed(build(b"good")) == [b"good"]
    inner = build(b"in")
    assert Reader().feed(bytes([0x7E, len(inner)]) + inner + b"\x01") == [b"in"]
    late = Reader()
    assert late.feed(b"\x7e\x20") == [] and late.feed(build(b"a")) == [] and late.feed(b"\0" * 40) == [b"a"]
    with pytest.raises(ValueError):
        build(b"x" * 256)
