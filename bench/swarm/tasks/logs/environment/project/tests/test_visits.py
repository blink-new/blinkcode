import pytest

from logtools.visits import *


def test_visits():
    found = visits([("ann", 0, "/"), ("ann", 10, "/buy")])
    assert found == [{"user": "ann", "start": 0, "end": 10, "pages": ["/", "/buy"]}]
    assert funnel(found, ["/", "/buy"]) == [1, 1]
