import pytest

from encoders.numbers import *


def test_numbers():
    assert write_uint(300) == b"\xac\x02" and read_uint(b"\xac\x02") == (300, 2)
    assert write_int(-1) == b"\x01" and unpack_list(pack_list([1, 5])) == [1, 5]
