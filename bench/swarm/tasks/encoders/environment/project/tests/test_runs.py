import pytest

from encoders.runs import *


def test_runs():
    assert unpack(pack(b"aaab")) == b"aaab"
    assert encode_runs("aaabcc") == "3ab2c" and decode_runs("3ab2c") == "aaabcc"
