import pytest

from machines.washing import *


def test_washing():
    washer = Washer({"quick": [("wash", 100), ("spin", 50)]})
    washer.start("quick", 0)
    assert washer.status(120) == {"state": "running", "phase": "spin", "left": 30, "locked": True}
