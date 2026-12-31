import pytest

from validators.accounts import *


def test_accounts():
    assert is_iban("DE89 3704 0044 0532 0130 00")
    assert format_iban("nl91abna0417164300") == "NL91 ABNA 0417 1643 00"
