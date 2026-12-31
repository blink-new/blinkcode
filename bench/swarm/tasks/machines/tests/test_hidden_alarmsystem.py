# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from machines.alarmsystem import *


def test_hidden():
    def make():
        return AlarmSystem("1234", {"front": "door", "back": "door", "hall": "motion", "kitchen": "smoke"})
    house = make()
    house.trigger(0, "hall"), house.trigger(1, "front")
    assert house.state == "off" and not house.arm(2, "1234")
    house.close(3, "front")
    assert house.arm(5, "1234") and not house.arm(6, "1234")
    house.trigger(10, "front"), house.trigger(11, "hall"), house.close(12, "front")
    assert house.at(34) == "leaving" and house.at(100) == "armed" and house.log == [(5, "leaving"), (35, "armed")]
    house.trigger(200, "front"), house.trigger(201, "hall")
    assert house.at(219) == "entering" and house.disarm(219, "1234") and house.state == "off" and house.log[-2:] == [(200, "entering"), (219, "off")]
    house.close(220, "front")
    house.arm(300, "1234"), house.trigger(400, "back")
    assert house.at(500) == "alarm" and house.log[-1] == (420, "alarm") and house.disarm(501, "1234") and not house.arm(502, "1234")
    still = make()
    still.arm(0, "1234"), still.trigger(5, "back")
    assert still.at(30) == "alarm" and still.log == [(0, "leaving"), (30, "alarm")]
    home = make()
    home.arm(0, "1234", stay=True), home.trigger(50, "hall")
    assert home.state == "armed"
    home.trigger(60, "kitchen")
    assert home.state == "alarm" and home.log[-1] == (60, "alarm")
    away = make()
    away.arm(0, "1234"), away.trigger(50, "hall")
    assert away.log == [(0, "leaving"), (30, "armed"), (50, "alarm")]
    thief = make()
    thief.arm(0, "1234")
    assert not thief.disarm(40, "1") and not thief.disarm(41, "2") and thief.state == "armed" and thief.disarm(42, "1234")
    assert not thief.arm(50, "x") and not thief.disarm(51, "y") and thief.state == "off" and not thief.disarm(52, "z") and thief.state == "alarm" and thief.disarm(53, "1234") and thief.state == "off"
    for call in [lambda: thief.trigger(60, "attic"), lambda: thief.close(60, "hall"), lambda: thief.close(60, "attic"), lambda: AlarmSystem("1", {"x": "laser"})]:
        with pytest.raises(ValueError):
            call()
