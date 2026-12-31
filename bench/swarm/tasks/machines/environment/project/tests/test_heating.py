import pytest

from machines.heating import *


def test_heating():
    heating = Heating({0: [(360, 20.0), (1320, 16.0)]})
    assert heating.wanted(0, 400) == 20.0 and heating.update(0, 0, 400, 18.0) is True
