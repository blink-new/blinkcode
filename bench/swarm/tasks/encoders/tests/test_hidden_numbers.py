# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from encoders.numbers import *


def test_hidden():
    assert write_uint(0) == b"\0" and write_uint(127) == b"\x7f" and write_uint(128) == b"\x80\x01" and write_uint(624485) == b"\xe5\x8e\x26" and read_uint(b"zz\xe5\x8e\x26z", 2) == (624485, 5)
    for bad in [b"", b"\x80", b"\x80\0", b"\xff\x80\0"]:
        with pytest.raises(ValueError):
            read_uint(bad)
    with pytest.raises(ValueError):
        write_uint(-1)
    assert [write_int(n)[0] for n in (0, -1, 1, -2, 63, -64)] == [0, 1, 2, 3, 126, 127] and read_int(write_int(-(2**70)) + b"x") == (-(2**70), 11)
    assert all(read_int(write_int(n))[0] == n for n in range(-300, 300))
    assert pack_list([]) == b"\0" and pack_list([-3, -3, 200]) == b"\x03\x05\0\xcb\x01" and unpack_list(b"\x03\x05\0\xcb\x01") == [-3, -3, 200] and unpack_list(b"\0") == []
    with pytest.raises(ValueError):
        pack_list([2, 1])
    for bad in [b"", b"\x02\x02", b"\0\0", b"\x01"]:
        with pytest.raises(ValueError):
            unpack_list(bad)
