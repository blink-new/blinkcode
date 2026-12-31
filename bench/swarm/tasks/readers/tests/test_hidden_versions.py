# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from readers.versions import *


def test_hidden():
    assert parse_version("v1.0.0-rc.1+build.5") == (1, 0, 0, ("rc", 1), "build.5")
    for bad in ["1.2", "01.2.3", "1.2.3-", "1.2.3-01", "1.2.3+", "a.b.c", "1.2.3 ", ""]:
        with pytest.raises(ValueError):
            parse_version(bad)
    order = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0"]
    assert all(compare(a, b) == -1 and compare(b, a) == 1 for a, b in zip(order, order[1:]))
    assert compare("1.0.0+a", "1.0.0+b") == 0
    for version, wanted, fits in [
        ("1.9.9", "^1.2.3", True), ("2.0.0", "^1.2.3", False), ("0.2.9", "^0.2.3", True), ("0.3.0", "^0.2.3", False),
        ("0.0.3", "^0.0.3", True), ("0.0.4", "^0.0.3", False), ("1.2.9", "~1.2.3", True), ("1.3.0", "~1.2.3", False),
        ("1.5.0", ">=1.2.0 <2.0.0", True), ("2.0.0", ">=1.2.0 <2.0.0", False), ("1.2.3", "1.2.3", True),
        ("1.3.0-beta", "^1.2.3", False), ("1.2.3-beta.2", ">=1.2.3-beta.1", True), ("1.2.4-beta", ">=1.2.3-beta.1", False),
        ("3.0.0", "*", True), ("3.0.0-a", "*", False), ("1.2.2", "^1.2.3", False), ("2.0.0-a", "^1.2.3 >=2.0.0-a", False),
    ]:
        assert satisfies(version, wanted) is fits, (version, wanted)
    with pytest.raises(ValueError):
        satisfies("1.0.0", "")
