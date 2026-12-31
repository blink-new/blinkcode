import pytest

from station.alarms import *


def test_alarms():
    alarm = Alarm(0, 1, 60)
    assert alarm.see(0, 5) is None and alarm.see(1, -1) == "on"
