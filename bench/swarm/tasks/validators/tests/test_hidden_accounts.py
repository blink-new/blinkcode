# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from validators.accounts import *


def test_hidden():
    assert is_iban("GB82 WEST 1234 5698 7654 32") and is_iban("no9386011117947") and is_iban("BE68539007547034")
    assert not is_iban("DE89370400440532013001") and not is_iban("DE8937040044053201300") and not is_iban("GB82  WEST12345698765432")
    assert not is_iban("") and not is_iban("DE") and not is_iban("8937040044053201300DE") and not is_iban("GB82-WEST-1234-5698-7654-32")
    assert format_iban("NO9386011117947") == "NO93 8601 1117 947"
    assert make_iban("de", "3704 0044 0532 0130 00") == "DE89370400440532013000"
    assert make_iban("GB", "WEST12345698765432") == "GB82WEST12345698765432" and make_iban("BE", "539007547034") == "BE68539007547034"
    for call in [lambda: format_iban("x"), lambda: make_iban("DE", "123")]:
        with pytest.raises(ValueError):
            call()
