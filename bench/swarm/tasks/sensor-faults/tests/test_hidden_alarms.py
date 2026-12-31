# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from station.alarms import *


def test_hidden():
    alarm = Alarm(0, 1, 60)
    values = [0, -0.1, 0.5, -1, 0.9, 1, 0.5, 0, -2]
    assert [alarm.see(at, value) for at, value in enumerate(values)] == [None, "on", None, None, None, "off", None, None, "on"]
    assert [alarm.see(at, None) for at in (10, 67, 68, 69, 500)] == [None, None, "lost", None, None]
    assert alarm.see(501, 0.5) == "back" and alarm.see(502, 0.5) is None and alarm.see(562, None) == "lost" and alarm.see(563, 3) == "off" and alarm.see(564, 3) is None
    assert alarm.see(700, None) == "lost" and alarm.see(701, -3) == "on"
    quiet = Alarm(0, 1, 60)
    assert [quiet.see(at, None) for at in (100, 159, 160, 161)] == [None, None, "lost", None] and quiet.see(162, 5) == "back"
    flat = Alarm(5, 0, 10)
    assert [flat.see(at, value) for at, value in enumerate([4, 5, 4])] == ["on", "off", "on"]
