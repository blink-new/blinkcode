import pytest

from machines.alarmsystem import *


def test_alarmsystem():
    system = AlarmSystem("1234", {"front": "door", "hall": "motion"})
    assert system.arm(0, "1234") and system.at(10) == "leaving" and system.at(30) == "armed"
