# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from machines.heating import *


def test_hidden():
    plan = {0: [(1320, 16.0), (360, 20.0)], 4: [(0, 21.0)]}
    heating = Heating(plan)
    assert [heating.wanted(*at) for at in [(0, 359), (0, 360), (0, 1319), (0, 1320), (3, 1439), (4, 0), (6, 1439), (0, 0)]] == [21.0, 20.0, 20.0, 16.0, 16.0, 21.0, 21.0, 21.0]
    assert [heating.update(at, 0, 600, value) for at, value in enumerate([19.5, 19.4, 20.0, 20.4, 20.5, 19.6, 19.5, 19.49])] == [False, True, True, True, False, False, False, True]
    assert heating.update(10, 0, 600, 25) is False
    heating.boost(23.0, 100, 50)
    assert heating.update(100, 0, 600, 22.0) is True and heating.update(149, 0, 600, 22.6) is True and heating.update(150, 0, 600, 22.6) is False
    heating.boost(25.0, 200, 1000), heating.boost(18.0, 201, 10)
    assert heating.update(205, 0, 600, 19.0) is False
    heating.boost(25.0, 300, 1000), heating.away(500)
    assert heating.update(300, 0, 600, 10.0) is False and heating.update(301, 0, 600, 6.4) is True and heating.update(302, 0, 600, 7.4) is True and heating.update(303, 0, 600, 7.5) is False and heating.update(500, 0, 600, 10.0) is True
    heating.away(9999), heating.away(None)
    assert heating.update(600, 0, 600, 24.0) is True and heating.update(601, 0, 600, None) is True and heating.update(1199, 0, 600, None) is True and heating.update(1200, 0, 600, None) is False
    assert heating.update(1300, 0, 600, 6.0) is True and heating.update(5000, 0, 600, None) is True
    heating.away(6000)
    assert heating.update(5001, 0, 600, None) is False
    fresh = Heating({}, low=5, swing=1)
    assert fresh.wanted(3, 3) == 5 and fresh.update(0, 0, 0, None) is False and fresh.update(1, 0, 0, 4.5) is True and fresh.update(2, 0, 0, 5.5) is True and fresh.update(3, 0, 0, 6) is False
    for bad in [{7: [(0, 1)]}, {0: [(1440, 1)]}, {0: [(-1, 1)]}]:
        with pytest.raises(ValueError):
            Heating(bad)
    with pytest.raises(ValueError):
        fresh.boost(20, 0, 0)
