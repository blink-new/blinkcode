import pytest

from station.frames import *


def test_frames():
    assert Reader().feed(build(b"hello")) == [b"hello"]
