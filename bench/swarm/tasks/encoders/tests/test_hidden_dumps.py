# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from encoders.dumps import *


def test_hidden():
    assert dump(b"") == "" and undump("") == b""
    assert dump(b"ab~\x7f", 4) == "00000000  61 62  7e 7f  |ab~.|\n00000004" and dump(b"abc", 2) == "00000000  61 62  |ab|\n00000002  63     |c|\n00000003" and dump(b"abcde", 5).splitlines()[0] == "00000000  61 62  63 64 65  |abcde|"
    lines = dump(b"\0" * 64 + b"x" * 16 + b"y").splitlines()
    assert lines[1] == "*" and lines[2].startswith("00000040  78 78") and lines[3].startswith("00000050  79 ") and lines[-1] == "00000051" and len(lines) == 5
    assert dump(b"\0" * 40).splitlines()[1:3] == ["*", "00000020  00 00 00 00 00 00 00 00                           |........|"]
    assert dump(b"*" * 32).splitlines()[-2:] == ["*", "00000020"]
    for data in [b"\0" * 64, b"a|b" * 30, bytes(range(256)) * 2, b"\0" * 33 + b"1", b"| " * 20]:
        for width in (1, 3, 4, 16, 20):
            assert undump(dump(data, width)) == data
    for bad in ["zz", "00000000  61", "*\n00000010", dump(b"abc").splitlines()[0], "00000004"]:
        with pytest.raises(ValueError):
            undump(bad)
