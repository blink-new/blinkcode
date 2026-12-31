import pytest

from money.splitting import *


def test_splitting():
    assert split(100, 3) == [34, 33, 33]
    assert by_weight(100, [1, 1, 2]) == [25, 25, 50]
