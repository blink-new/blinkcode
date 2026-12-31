# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from validators.cards import *


def test_hidden():
    assert not is_card("4111 1111 1111 1112") and not is_card("") and not is_card("4111  1111 1111 1111")
    assert not is_card("4111 1111-1111 1111") and not is_card(" 4111111111111111") and is_card("4111-1111-1111-1111")
    assert not is_card("0") and not is_card("00000000000") and is_card("000000000000")
    assert not is_card("\u0664111111111111111")
    assert [brand(n) for n in ["4222222222222", "5555555555554444", "2223003122003222", "6011111111111117", "3530111333300000", "4111111111111112"]] == ["visa", "mastercard", "mastercard", "discover", None, None]
    assert mask("4111 1111 1111 1111") == "**** **** **** 1111" and mask("378282246310005") == "***********0005"
    with pytest.raises(ValueError):
        mask("1234")
