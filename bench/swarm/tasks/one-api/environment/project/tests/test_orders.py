import pytest

from api.orders import *


def test_orders():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"customer": "x", "cents": 5}}) == (201, {"id": 1, "customer": "x", "cents": 5})
