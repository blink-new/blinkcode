import pytest

from validators.addresses import *


def test_addresses():
    assert parse_ipv4("0.0.1.0") == 256
    assert in_network("10.1.2.3", "10.0.0.0/8")
