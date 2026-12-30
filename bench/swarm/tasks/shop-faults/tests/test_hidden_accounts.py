# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from shop.accounts import *


def test_hidden():
    accounts = Accounts()
    accounts.create(" Ann@Example.com", "pw")
    for again in ["ann@example.com", "ANN@example.com "]:
        with pytest.raises(ValueError):
            accounts.create(again, "x")
    assert accounts.login("ANN@EXAMPLE.COM", "pw", 0) and not accounts.login("bob@example.com", "pw", 0)
    for at in range(4):
        assert not accounts.login("ann@example.com", "no", at)
    assert accounts.login("ann@example.com", "pw", 5)
    for at in range(10, 15):
        assert not accounts.login("ann@example.com", "no", at)
    assert not accounts.login("ann@example.com", "pw", 15) and not accounts.login("ann@example.com", "no", 600) and not accounts.login("ann@example.com", "pw", 613)
    assert accounts.login("ann@example.com", "pw", 614)
    for at in range(1000, 1004):
        accounts.login("ann@example.com", "no", at)
    assert accounts.login("ann@example.com", "pw", 1004)
    token = accounts.link("Ann@example.com", 0)
    assert accounts.login_with_link(token, 899) == "ann@example.com" and accounts.login_with_link(token, 899) is None
    assert accounts.login_with_link(accounts.link("ann@example.com", 0), 900) is None and accounts.login_with_link("made up", 0) is None
    old, new = accounts.link("ann@example.com", 0), accounts.link(" ANN@example.com", 1)
    assert old != new and accounts.login_with_link(old, 2) is None and accounts.login_with_link(new, 2) == "ann@example.com"
    accounts.create("bob@example.com", "b")
    one, two = accounts.link("ann@example.com", 0), accounts.link("bob@example.com", 0)
    assert accounts.login_with_link(one, 1) == "ann@example.com" and accounts.login_with_link(two, 1) == "bob@example.com"
    with pytest.raises(KeyError):
        accounts.link("nobody@example.com", 0)
