# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from validators.names import *


def test_hidden():
    assert is_host("localhost") and is_host("a.b.") and is_host("xn--bcher-kva.example") and is_host("1a.2b") and is_host("a" * 63 + ".b")
    for bad in ["", ".", "a..b", "-a.b", "a-.b", "a" * 64, "1.2.3.4", "a_b.c", "é.com", "a.b..", "a b", ".a", "a\n", ".".join(["a" * 49] * 6)]:
        assert not is_host(bad), bad
    assert is_host(".".join(["a" * 49] * 5) + ".abc") and is_host(".".join(["a" * 49] * 5) + ".abc.")
    for good in ["x@y.co", "a+b!#$%&'*/=?^_`{|}~-@y-z.example.org", "1@2b.c3", "a" * 64 + "@b.cc"]:
        assert is_email(good), good
    for bad in ["a@b", "a@@b.cc", ".a@b.cc", "a.@b.cc", "a..b@c.dd", "a b@c.dd", "@b.cc", "a@", "a@b.cc.", "ü@b.cc", "a" * 65 + "@b.cc", "a@-b.cc", "a@b.123", "a@b.cc\n"]:
        assert not is_email(bad), bad
    assert split_host("A.B.Example.CO.uk.") == ("a.b", "example.co.uk") and split_host("example.com") == ("", "example.com") and split_host("shop.com.au") == ("", "shop.com.au")
    for bad in ["localhost", "co.uk", "a..b"]:
        with pytest.raises(ValueError):
            split_host(bad)
