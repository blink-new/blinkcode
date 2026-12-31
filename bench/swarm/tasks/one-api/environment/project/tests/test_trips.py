import pytest

from api.trips import *


def test_trips():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"city": "x", "days": 5}}) == (201, {"id": 1, "city": "x", "days": 5})
