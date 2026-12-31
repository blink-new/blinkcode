import pytest

from station.reports import *


def test_reports():
    assert table([("Rome", 20, 21)]) == ["Rome    21.0 ^"]
    assert summary([("Rome", 20, 21)]) == "1 station, mean 21.0, 0 missing"
