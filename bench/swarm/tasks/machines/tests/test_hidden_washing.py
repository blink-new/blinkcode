# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from machines.washing import *


def test_hidden():
    programs = {"full": [("fill", 10), ("wash", 100), ("rinse", 50), ("spin", 40)], "dry": [("spin", 40)]}
    def ask(washer, now):
        found = washer.status(now)
        return found["state"], found["phase"], found["left"], found["locked"]
    washer = Washer(programs)
    assert ask(washer, 0) == ("idle", None, 0, False)
    washer.start("full", 0, delay=20)
    assert ask(washer, 5) == ("delayed", None, 215, False) and ask(washer, 20) == ("running", "fill", 200, True) and ask(washer, 30) == ("running", "wash", 190, True) and ask(washer, 219) == ("running", "spin", 1, True) and ask(washer, 220) == ("done", None, 0, False)
    washer.door(230)
    assert ask(washer, 230)[0] == "idle"
    washer.start("full", 300)
    washer.pause(350)
    assert ask(washer, 360) == ("paused", "wash", 150, False)
    washer.door(400), washer.resume(500)
    assert ask(washer, 500) == ("running", "wash", 150, True) and ask(washer, 630)[1] == "spin"
    washer.pause(640)
    assert ask(washer, 650) == ("paused", "spin", 40, True) and ask(washer, 700)[3] is False
    with pytest.raises(ValueError):
        washer.door(699)
    washer.resume(710)
    assert ask(washer, 749) == ("running", "spin", 1, True) and ask(washer, 750)[0] == "done"
    washer.start("full", 800), washer.stop(805)
    assert ask(washer, 805) == ("idle", None, 0, False)
    washer.start("full", 900), washer.stop(950)
    assert ask(washer, 960) == ("running", "drain", 20, True) and ask(washer, 980) == ("idle", None, 0, False)
    washer.start("dry", 1000), washer.stop(1010)
    assert ask(washer, 1020) == ("idle", None, 0, True) and ask(washer, 1070)[3] is False
    washer.start("full", 1100, delay=50), washer.door(1110)
    assert ask(washer, 1300)[0] == "idle"
    washer.start("full", 1400), washer.pause(1500), washer.stop(1600)
    assert ask(washer, 1600)[1] == "drain" and ask(washer, 1630)[0] == "idle"
    washer.start("dry", 2000)
    for call in [lambda: washer.start("dry", 2001), lambda: washer.resume(2001), lambda: washer.door(2001)]:
        with pytest.raises(ValueError):
            call()
    assert ask(washer, 2039)[2] == 1
    for call in [lambda: washer.pause(2050), lambda: washer.stop(2050), lambda: washer.start("none", 2050), lambda: washer.start("dry", 2050, -1)]:
        with pytest.raises(ValueError):
            call()
    washer.start("dry", 2100)
    assert ask(washer, 2100) == ("running", "spin", 40, True)
