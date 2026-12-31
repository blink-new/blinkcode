import pytest

from measures.timers import *


def test_timers():
    assert parse_times("Bake for 25 to 30 minutes, then rest 1 hour") == [(1500, 1800), (3600, 3600)]
    assert schedule({"egg": [("boil", 300, False)]}, 1000) == {"egg": [("boil", 700, 1000)]}
