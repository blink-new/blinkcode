import pytest

from shop.accounts import *


def test_accounts():
    accounts = Accounts()
    accounts.create("ann@example.com", "pw")
    assert accounts.login("ann@example.com", "pw", 0) and not accounts.login("ann@example.com", "no", 0)
