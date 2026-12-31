import pytest

from encoders.dumps import *


def test_dumps():
    assert dump(b"Hello world.\n").splitlines()[0] == "00000000  48 65 6c 6c 6f 20 77 6f  72 6c 64 2e 0a           |Hello world..|"
    assert undump(dump(b"abc")) == b"abc"
