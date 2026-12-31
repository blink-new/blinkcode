# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from validators.addresses import *


def test_hidden():
    assert parse_ipv4("255.255.255.255") == 2**32 - 1 and format_ipv4(3232235521) == "192.168.0.1"
    for bad in ["1.2.3", "1.2.3.4.5", "01.2.3.4", "256.1.1.1", "1.2.3.", "a.b.c.d", " 1.2.3.4", "1.2.3.-4", ""]:
        with pytest.raises(ValueError):
            parse_ipv4(bad)
    with pytest.raises(ValueError):
        format_ipv4(2**32)
    assert not in_network("11.0.0.0", "10.0.0.0/8") and in_network("8.8.8.8", "0.0.0.0/0") and in_network("1.2.3.4", "1.2.3.4") and not in_network("1.2.3.5", "1.2.3.4/32")
    for bad in ["10.0.0.1/8", "10.0.0.0/33", "10.0.0.0/", "10.0.0.0/08"]:
        with pytest.raises(ValueError):
            in_network("1.1.1.1", bad)
    assert merge(["10.0.0.0/25", "10.0.0.128/25", "10.0.1.0/24", "10.0.0.7"]) == ["10.0.0.0/23"]
    assert merge(["10.0.1.0/24", "10.0.2.0/24"]) == ["10.0.1.0/24", "10.0.2.0/24"]
    assert merge([]) == [] and merge(["1.1.1.1", "1.1.1.1/32"]) == ["1.1.1.1/32"] and merge(["0.0.0.0/1", "128.0.0.0/1"]) == ["0.0.0.0/0"]
    assert merge(["9.0.0.0/8", "10.0.0.0/8", "11.0.0.0/8", "8.0.0.0/8"]) == ["8.0.0.0/6"]
