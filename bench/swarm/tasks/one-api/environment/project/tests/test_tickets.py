import pytest

from api.tickets import *


def test_tickets():
    reset()
    user = {"id": 1, "role": "admin"}
    assert handle({"method": "GET"}) == (401, {"error": "unauthenticated", "field": None})
    assert handle({"method": "POST", "user": user, "body": {"subject": "x", "priority": 5}}) == (201, {"id": 1, "subject": "x", "priority": 5})
