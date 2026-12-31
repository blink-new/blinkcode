import pytest

from api.users import *


def test_users():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"name": "x", "age": 5}}) == (201, {"id": 1, "name": "x", "age": 5})
