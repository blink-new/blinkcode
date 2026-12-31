# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from encoders.runs import *


def test_hidden():
    apple = bytes.fromhex("AAAAAA80002AAAAAAAAA80002A22AAAAAAAAAAAAAAAAAAAA")
    assert pack(apple) == bytes.fromhex("FEAA0280002AFDAA0380002A22F7AA") and unpack(bytes.fromhex("FEAA0280002AFDAA0380002A22F7AA")) == apple
    assert pack(b"") == b"" and pack(b"a") == b"\0a" and pack(b"aa") == b"\xffa" and pack(b"baac") == b"\x03baac" and pack(b"aab") == b"\xffa\0b"
    assert pack(b"x" * 130) == b"\x81x\xffx" and pack(b"x" * 129) == b"\x81x\0x" and unpack(b"\x80\0a\x80") == b"a"
    long = bytes(range(200))
    assert pack(long) == b"\x7f" + long[:128] + b"\x47" + long[128:] and unpack(pack(long)) == long
    for bad in [b"\x01a", b"\xff", b"\0"]:
        with pytest.raises(ValueError):
            unpack(bad)
    assert encode_runs("") == "" and encode_runs("1122\\\\") == "2\\12\\22\\\\" and encode_runs("\n\n x") == "2\n x" and encode_runs("7") == "\\7"
    assert decode_runs("12a\\3") == "a" * 12 + "3" and decode_runs("") == ""
    for bad in ["1a", "0a", "03a", "3", "a\\", "\\a", "2"]:
        with pytest.raises(ValueError):
            decode_runs(bad)
    for text in ["aaaa1111\\\\\\bb", "ab" * 9, "0", "\n" * 11]:
        assert decode_runs(encode_runs(text)) == text
