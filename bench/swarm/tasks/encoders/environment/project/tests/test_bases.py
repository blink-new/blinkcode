import pytest

from encoders.bases import *


def test_bases():
    assert encode58(b"hello world") == "StV1DL6CwTryKyV" and decode58("StV1DL6CwTryKyV") == b"hello world"
    assert encode32(b"foobar") == "CSQPYRK1E8"
