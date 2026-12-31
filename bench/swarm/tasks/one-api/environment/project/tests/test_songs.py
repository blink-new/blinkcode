import pytest

from api.songs import *


def test_songs():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"artist": "x", "seconds": 5}}) == (201, {"id": 1, "artist": "x", "seconds": 5})
