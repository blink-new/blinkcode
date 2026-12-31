import pytest

from api.products import *


def test_products():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"title": "x", "stock": 5}}) == (201, {"id": 1, "title": "x", "stock": 5})
