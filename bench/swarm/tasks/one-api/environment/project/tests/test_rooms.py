import pytest

from api.rooms import *


def test_rooms():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"label": "x", "seats": 5}}) == (201, {"id": 1, "label": "x", "seats": 5})
