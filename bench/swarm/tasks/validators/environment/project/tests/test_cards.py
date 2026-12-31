import pytest

from validators.cards import *


def test_cards():
    assert is_card("4111 1111 1111 1111")
    assert brand("378282246310005") == "amex"
