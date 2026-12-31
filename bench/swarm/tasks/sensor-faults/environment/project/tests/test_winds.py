import pytest

from station.winds import *


def test_winds():
    assert mean_direction([(1, 80), (1, 100)]) == 90 and name(90) == "E"
