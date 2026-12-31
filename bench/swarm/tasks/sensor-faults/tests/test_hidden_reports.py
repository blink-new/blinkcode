# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.reports import *


def test_hidden():
    rows = [("Rome", 20, 19.5), ("Oslo", None, -0.04), ("Bern", 3, None), ("Ulm", -1, -1.25), ("Aarau", None, None), ("Bonn", 0.1, 0.6), ("Kiel", 0.2, 0.6), ("Nizza", 5, -1.25)]
    assert table(rows) == ["Nizza    -1.3 v", "Ulm      -1.3 =", "Oslo      0.0", "Bonn      0.6 ^", "Kiel      0.6 =", "Rome     19.5 v", "Aarau       -", "Bern        -"]
    assert table([]) == [] and table([("a", 1, 0)]) == ["a     0.0 v"] and table([("a", 0, 0.25), ("b", 0, 1000.05)]) == ["a     0.3 =", "b  1000.1 ^"]
    assert summary(rows) == "8 stations, mean 3.0, 2 missing" and summary([("a", 1, None)]) == "1 station, mean -, 1 missing" and summary([]) == "0 stations, mean -, 0 missing" and summary([("a", 0, 0)]) == "1 station, mean 0.0, 0 missing"
