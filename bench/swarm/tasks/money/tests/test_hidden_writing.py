# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from money.writing import *


def test_hidden():
    assert format_money(-5) == "-$0.05" and format_money(500, "CHF") == "CHF 5.00" and format_money(1234567, "JPY") == "¥1,234,567"
    assert format_money(-123450, "EUR", "de") == "-1.234,50\u00a0€" and format_money(123456789, "EUR", "fr") == "1\u202f234\u202f567,89\u00a0€" and format_money(1000, "JPY", "de") == "1.000\u00a0¥" and format_money(0, "GBP") == "£0.00"
    for bad in [("XYZ", "en"), ("USD", "xx")]:
        with pytest.raises(ValueError):
            format_money(1, *bad)
    for text, cents in {"1.234,50": 123450, "5 €": 500, "-3.5": -350, "(12.00)": -1200, "1,234": 123400, "1.234": 123400, "1,234,567.8": 123456780, "0,07": 7, " CHF 5 ": 500, "-$5": -500, "$-5": -500, "1234,5": 123450, "1234.56": 123456}.items():
        assert parse_money(text) == cents, text
    for bad in ["", "abc", "1,23,456", "1.2.3", "1,234,5", "--5", "(-5)", "5,", ".5", "1 234", "$", "1,2345", "5€5"]:
        with pytest.raises(ValueError):
            parse_money(bad)
