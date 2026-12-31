import pytest

from api.books import *


def test_books():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"author": "x", "pages": 5}}) == (201, {"id": 1, "author": "x", "pages": 5})
